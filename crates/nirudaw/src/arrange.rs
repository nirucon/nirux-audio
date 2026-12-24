//! Song arrangement: time inserted, taken out and copied across the
//! whole project at once (every track's clips and automation, the
//! master's automation, markers, parts, the loop and punch ranges, the
//! tempo and meter maps). Each is one Op (`Op::InsertTime`,
//! `Op::DeleteTime`, `Op::CopyTime`), so one undo step. Times are beats;
//! the UI gives whole bars (`bars_at`). Clips across an edge are cut
//! there (`ops::split_clip`), automation holds its value across new time
//! and keeps its value at a cut.
use crate::model::*;
use crate::ops::split_clip;
use crate::tempo::TempoMap;
use std::sync::Arc;

const EPS: f64 = 1e-6;

/// A lane's piece being copied: the track (0: the master), the target,
/// the points (from the range start) and the value at the place it goes.
type LaneCopy = (u32, Target, Vec<(f64, f32)>, Option<f32>);

/// `n` whole bars from the bar line at or before `beat`: (start, len).
pub fn bars_at(p: &Project, beat: f64, n: u32) -> (f64, f64) {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    if tm.free {
        let s = beat.max(0.0).floor();
        return (s, n.max(1) as f64);
    }
    let bar = tm.bar_of(beat.max(0.0)).0;
    let s = tm.bar_start(bar);
    (s, tm.bar_start(bar + n.max(1) as i64) - s)
}

/// The range the arrangement keys work on: the loop when it is on (its
/// ends moved out to bar lines), else the bar at `beat`.
pub fn range_at(p: &Project, beat: f64) -> (f64, f64) {
    let l = &p.looping;
    let tm = TempoMap::new(&p.time, p.sample_rate);
    if l.on && l.end > l.start + EPS {
        if tm.free {
            return (l.start.floor(), l.end.ceil());
        }
        let s = tm.bar_start(tm.bar_of(l.start).0);
        let e = tm.next_bar_line(l.end - EPS);
        return (s, e.max(s + tm.bar_len(s)));
    }
    let (s, len) = bars_at(p, beat, 1);
    (s, s + len)
}

/// Automation points with `len` beats of new time at `at`: later points
/// move on, the value at `at` holds across the new time.
pub fn lane_insert(points: &mut Vec<(f64, f32)>, at: f64, len: f64) {
    if !points.iter().any(|p| p.0 >= at - EPS) {
        return;
    }
    let before = points.first().is_some_and(|p| p.0 < at - EPS);
    let v = value_at(points, at).unwrap_or(0.0);
    let exact = points.iter().any(|p| (p.0 - at).abs() <= EPS);
    for p in points.iter_mut() {
        if p.0 >= at - EPS {
            p.0 += len;
        }
    }
    if before {
        points.push((at, v));
        if !exact {
            points.push((at + len, v));
        }
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
}

/// Automation points with `start..end` taken out: the value at `start`
/// stays until there, the value at `end` goes on from `start`.
pub fn lane_delete(points: &mut Vec<(f64, f32)>, start: f64, end: f64) {
    if points.is_empty() {
        return;
    }
    let len = end - start;
    let vs = value_at(points, start).unwrap_or(0.0);
    let ve = value_at(points, end).unwrap_or(0.0);
    let any_before = points.iter().any(|p| p.0 < start - EPS);
    let at_start = points.iter().any(|p| (p.0 - start).abs() <= EPS);
    let any_after = points.iter().any(|p| p.0 > end + EPS);
    let at_end = points.iter().any(|p| (p.0 - end).abs() <= EPS);
    let mut out: Vec<(f64, f32)> = points
        .iter()
        .filter(|p| p.0 <= start + EPS)
        .copied()
        .collect();
    if any_before && !at_start {
        out.push((start, vs));
    }
    if any_after && !at_end {
        out.push((start, ve));
    }
    out.extend(
        points
            .iter()
            .filter(|p| p.0 >= end - EPS && p.0 > start + EPS)
            .map(|p| (p.0 - len, p.1)),
    );
    if out.is_empty() {
        // Only points inside: the value at the end carries on.
        out.push((start, ve));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    *points = out;
}

/// A beat after `start..end` is taken out.
fn map_delete(b: f64, start: f64, end: f64) -> f64 {
    if b <= start {
        b
    } else if b >= end {
        b - (end - start)
    } else {
        start
    }
}

/// How far before an edit a tempo ramp running through it is sealed.
const SEAL: f64 = 1e-3;

/// A tempo ramp running through `at` ends just before it (a point with
/// the tempo the ramp has reached there), so an edit at `at` does not
/// bend the ramp towards another point.
fn seal_ramp(p: &mut Project, at: f64) {
    let t = &p.time;
    let Some(i) = t.tempo.iter().rposition(|q| q.beat < at - SEAL - EPS) else {
        return;
    };
    if !t.tempo[i].ramp || i + 1 >= t.tempo.len() {
        return;
    }
    if t.tempo.iter().any(|q| (q.beat - (at - SEAL)).abs() <= EPS) {
        return;
    }
    let bpm = TempoMap::new(t, p.sample_rate).bpm_at(at - SEAL);
    p.time.tempo.push(TempoPoint {
        beat: at - SEAL,
        bpm,
        ramp: false,
    });
    p.time.tempo.sort_by(|a, b| a.beat.total_cmp(&b.beat));
}

/// Whether the tempo in force at `beat` glides (a ramp).
fn ramps_at(t: &Time, beat: f64) -> bool {
    t.tempo
        .iter()
        .rposition(|q| q.beat <= beat + EPS)
        .is_some_and(|i| t.tempo[i].ramp && i + 1 < t.tempo.len())
}

/// Insert `len` beats of empty time at `at`.
pub fn insert_time(p: &mut Project, at: f64, len: f64) {
    if len <= EPS || !at.is_finite() || !len.is_finite() {
        return;
    }
    let at = at.max(0.0);
    seal_ramp(p, at);
    let tm = TempoMap::new(&p.time, p.sample_rate);
    for ti in 0..p.tracks.len() {
        let clips = p.tracks[ti].clips.clone();
        let touched = clips.iter().any(|c| clip_end(c, &tm) > at + EPS);
        let lanes = p.tracks[ti]
            .automation
            .iter()
            .any(|l| l.points.iter().any(|q| q.0 >= at - EPS));
        if !touched && !lanes {
            continue;
        }
        let mut out: Vec<Arc<Clip>> = Vec::with_capacity(clips.len() + 1);
        for c in clips {
            if c.start >= at - EPS {
                let mut n = (*c).clone();
                n.start += len;
                out.push(Arc::new(n));
            } else if clip_end(&c, &tm) > at + EPS {
                let rid = p.new_id();
                let (l, mut r) = split_clip(&c, at, rid, &tm);
                r.start += len;
                out.push(Arc::new(l));
                out.push(Arc::new(r));
            } else {
                out.push(c);
            }
        }
        out.sort_by(|a, b| a.start.total_cmp(&b.start));
        let t = Arc::make_mut(&mut p.tracks[ti]);
        t.clips = out;
        for l in t.automation.iter_mut() {
            lane_insert(&mut l.points, at, len);
        }
    }
    for l in p.master.automation.iter_mut() {
        lane_insert(&mut l.points, at, len);
    }
    for m in p.markers.iter_mut() {
        if m.beat >= at - EPS {
            m.beat += len;
        }
    }
    for l in p.lyrics.iter_mut() {
        if l.beat >= at - EPS {
            l.beat += len;
        }
    }
    for part in p.parts.iter_mut() {
        if part.start >= at - EPS {
            part.start += len;
            part.end += len;
        } else if part.end > at + EPS {
            part.end += len;
        }
    }
    for song in p.songs.iter_mut() {
        if song.start >= at - EPS {
            song.start += len;
            song.end += len;
        } else if song.end > at + EPS {
            song.end += len;
        }
    }
    for r in [&mut p.looping, &mut p.punch] {
        if r.start >= at - EPS && r.end > r.start {
            r.start += len;
            r.end += len;
        } else if r.end > at + EPS {
            r.end += len;
        }
    }
    for t in p.time.tempo.iter_mut() {
        if t.beat >= at - EPS && t.beat > EPS {
            t.beat += len;
        }
    }
    for m in p.time.meter.iter_mut() {
        if m.beat >= at - EPS && m.beat > EPS {
            m.beat += len;
        }
    }
}

/// Take `start..end` out of the song: what is in it goes, later things
/// move back by its length.
pub fn delete_time(p: &mut Project, start: f64, end: f64) {
    if end <= start + EPS || !start.is_finite() || !end.is_finite() {
        return;
    }
    let start = start.max(0.0);
    let len = end - start;
    seal_ramp(p, start);
    let ramp_end = ramps_at(&p.time, end);
    let tm = TempoMap::new(&p.time, p.sample_rate);
    for ti in 0..p.tracks.len() {
        let clips = p.tracks[ti].clips.clone();
        let touched = clips.iter().any(|c| clip_end(c, &tm) > start + EPS);
        let lanes = p.tracks[ti]
            .automation
            .iter()
            .any(|l| l.points.iter().any(|q| q.0 > start + EPS));
        if !touched && !lanes {
            continue;
        }
        let mut out: Vec<Arc<Clip>> = Vec::with_capacity(clips.len() + 1);
        for c in clips {
            let (cs, ce) = (c.start, clip_end(&c, &tm));
            if ce <= start + EPS {
                out.push(c);
            } else if cs >= end - EPS {
                let mut n = (*c).clone();
                n.start -= len;
                out.push(Arc::new(n));
            } else if cs >= start - EPS && ce <= end + EPS {
                // Inside: gone.
            } else {
                // Across an edge: keep what is outside.
                if cs < start - EPS {
                    let rid = p.new_id();
                    let (l, _) = split_clip(&c, start, rid, &tm);
                    out.push(Arc::new(l));
                }
                if ce > end + EPS {
                    let (_, mut r) = split_clip(&c, end, c.id, &tm);
                    if cs < start - EPS {
                        r.id = p.new_id();
                    }
                    r.start = start;
                    out.push(Arc::new(r));
                }
            }
        }
        out.sort_by(|a, b| a.start.total_cmp(&b.start));
        let t = Arc::make_mut(&mut p.tracks[ti]);
        t.clips = out;
        for l in t.automation.iter_mut() {
            lane_delete(&mut l.points, start, end);
        }
    }
    for l in p.master.automation.iter_mut() {
        lane_delete(&mut l.points, start, end);
    }
    p.markers
        .retain(|m| !(m.beat >= start - EPS && m.beat < end - EPS));
    for m in p.markers.iter_mut() {
        if m.beat >= end - EPS {
            m.beat -= len;
        }
    }
    p.lyrics
        .retain(|l| !(l.beat >= start - EPS && l.beat < end - EPS));
    for l in p.lyrics.iter_mut() {
        if l.beat >= end - EPS {
            l.beat -= len;
        }
    }
    for part in p.parts.iter_mut() {
        part.start = map_delete(part.start, start, end);
        part.end = map_delete(part.end, start, end);
    }
    p.parts.retain(|q| q.end > q.start + EPS);
    for song in p.songs.iter_mut() {
        song.start = map_delete(song.start, start, end);
        song.end = map_delete(song.end, start, end);
    }
    p.songs.retain(|q| q.end > q.start + EPS);
    for r in [&mut p.looping, &mut p.punch] {
        let (a, b) = (
            map_delete(r.start, start, end),
            map_delete(r.end, start, end),
        );
        if b > a + EPS {
            r.start = a;
            r.end = b;
        } else {
            r.on = false;
        }
    }
    // Tempo and meter: the one in force at `end` goes on from `start`.
    let bpm_end = tm.bpm_at(end);
    let (num, den) = tm.meter_at(end);
    let had_t = p.time.tempo.iter().any(|t| (t.beat - end).abs() <= EPS);
    let had_m = p.time.meter.iter().any(|m| (m.beat - end).abs() <= EPS);
    p.time
        .tempo
        .retain(|t| t.beat <= start + EPS || t.beat >= end - EPS);
    p.time
        .meter
        .retain(|m| m.beat <= start + EPS || m.beat >= end - EPS);
    for t in p.time.tempo.iter_mut() {
        if t.beat >= end - EPS && t.beat > start + EPS {
            t.beat -= len;
        }
    }
    for m in p.time.meter.iter_mut() {
        if m.beat >= end - EPS && m.beat > start + EPS {
            m.beat -= len;
        }
    }
    if !had_t {
        let now = TempoMap::new(&p.time, p.sample_rate).bpm_at(start);
        if (now - bpm_end).abs() > 1e-9 {
            p.time.tempo.retain(|t| (t.beat - start).abs() > EPS);
            p.time.tempo.push(TempoPoint {
                beat: start,
                bpm: bpm_end,
                ramp: ramp_end,
            });
        }
    }
    if !had_m {
        let now = TempoMap::new(&p.time, p.sample_rate).meter_at(start);
        if now != (num, den) {
            p.time.meter.retain(|m| (m.beat - start).abs() > EPS);
            p.time.meter.push(MeterPoint {
                beat: start,
                num,
                den,
            });
        }
    }
    tidy_time(&mut p.time);
}

/// Tempo and meter points in order, at most one per beat, none that
/// repeats the one before (the first stays).
fn tidy_time(t: &mut Time) {
    t.tempo.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    t.meter.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let mut tempo: Vec<TempoPoint> = Vec::with_capacity(t.tempo.len());
    for p in &t.tempo {
        match tempo.last_mut() {
            Some(l) if (l.beat - p.beat).abs() <= EPS => *l = *p,
            // The same tempo again is no change (unless a ramp is involved).
            Some(l) if (l.bpm - p.bpm).abs() <= 1e-9 && !l.ramp && !p.ramp => {}
            _ => tempo.push(*p),
        }
    }
    let mut meter: Vec<MeterPoint> = Vec::with_capacity(t.meter.len());
    for p in &t.meter {
        match meter.last_mut() {
            Some(l) if (l.beat - p.beat).abs() <= EPS => *l = *p,
            Some(l) if l.num == p.num && l.den == p.den => {}
            _ => meter.push(*p),
        }
    }
    if !tempo.is_empty() {
        t.tempo = tempo;
    }
    if !meter.is_empty() {
        t.meter = meter;
    }
}

/// The name of a copied part: "VERSE" -> "VERSE 2", "VERSE 2" -> "VERSE 3".
pub fn next_name(name: &str) -> String {
    let t = name.trim();
    if let Some((head, n)) = t.rsplit_once(' ') {
        if let Ok(k) = n.parse::<u32>() {
            return format!("{head} {}", k + 1);
        }
    }
    if t.is_empty() {
        "PART 2".into()
    } else {
        format!("{t} 2")
    }
}

/// Copy `start..end` (every track's clips and automation, the master's
/// automation, markers, the parts inside it, tempo and meter changes)
/// into new time inserted at `to` (a bar line): verse to verse 2.
pub fn copy_time(p: &mut Project, start: f64, end: f64, to: f64) {
    if end <= start + EPS || !start.is_finite() || !to.is_finite() {
        return;
    }
    let len = end - start;
    let to = to.max(0.0);
    seal_ramp(p, end);
    let ramp_start = ramps_at(&p.time, start);
    let tm = TempoMap::new(&p.time, p.sample_rate);
    // What the range holds, relative to `start`.
    let mut clips: Vec<(u32, Clip)> = Vec::new();
    for t in &p.tracks {
        for c in &t.clips {
            let (cs, ce) = (c.start, clip_end(c, &tm));
            if ce <= start + EPS || cs >= end - EPS {
                continue;
            }
            let mut k = (**c).clone();
            if cs < start - EPS {
                k = split_clip(&k, start, 0, &tm).1;
            }
            if clip_end(&k, &tm) > end + EPS {
                k = split_clip(&k, end, 0, &tm).0;
            }
            k.start -= start;
            clips.push((t.id, k));
        }
    }
    let seg = |pts: &[(f64, f32)]| -> Option<Vec<(f64, f32)>> {
        if pts.is_empty() {
            return None;
        }
        let mut v = vec![(0.0, value_at(pts, start).unwrap_or(0.0))];
        v.extend(
            pts.iter()
                .filter(|q| q.0 > start + EPS && q.0 < end - EPS)
                .map(|q| (q.0 - start, q.1)),
        );
        v.push((len, value_at(pts, end - EPS).unwrap_or(0.0)));
        Some(v)
    };
    let lanes: Vec<LaneCopy> = p
        .tracks
        .iter()
        .flat_map(|t| t.automation.iter().map(move |l| (t.id, l)))
        .chain(p.master.automation.iter().map(|l| (0, l)))
        .filter_map(|(id, l)| {
            seg(&l.points).map(|s| (id, l.target.clone(), s, value_at(&l.points, to)))
        })
        .collect();
    let markers: Vec<Marker> = p
        .markers
        .iter()
        .filter(|m| m.beat >= start - EPS && m.beat < end - EPS)
        .cloned()
        .collect();
    let parts: Vec<Part> = p
        .parts
        .iter()
        .filter(|q| q.start >= start - EPS && q.end <= end + EPS)
        .cloned()
        .collect();
    let lyrics: Vec<LyricItem> = p
        .lyrics
        .iter()
        .filter(|l| l.beat >= start - EPS && l.beat < end - EPS)
        .cloned()
        .collect();
    let tempo_in: Vec<TempoPoint> = p
        .time
        .tempo
        .iter()
        .filter(|t| t.beat > start + EPS && t.beat < end - EPS)
        .copied()
        .collect();
    let meter_in: Vec<MeterPoint> = p
        .time
        .meter
        .iter()
        .filter(|m| m.beat > start + EPS && m.beat < end - EPS)
        .copied()
        .collect();
    let (bpm_s, bpm_to) = (tm.bpm_at(start), tm.bpm_at(to));
    let (met_s, met_to) = (tm.meter_at(start), tm.meter_at(to));
    let mut linked: Vec<(u32, u32)> = Vec::new();

    insert_time(p, to, len);
    // A copy put right after the song it comes from (CHORUS duplicated
    // at the song's end) belongs to that song.
    for song in p.songs.iter_mut() {
        if (song.end - to).abs() <= EPS && start >= song.start - EPS && end <= song.end + EPS {
            song.end += len;
        }
    }

    for (tid, mut c) in clips {
        c.id = p.new_id();
        c.start += to;
        if let Some(t) = p.track_mut(tid) {
            let at = t.clips.partition_point(|x| x.start <= c.start);
            t.clips.insert(at, Arc::new(c));
        }
    }
    for (tid, target, s, hold) in lanes {
        let list = if tid == 0 {
            &mut p.master.automation
        } else {
            match p.track_mut(tid) {
                Some(t) => &mut t.automation,
                None => continue,
            }
        };
        if let Some(l) = list.iter_mut().find(|l| l.target == target) {
            // The held value in the new time goes; the copy comes in, and
            // after it the value that was at `to` goes on.
            let after = l.points.iter().any(|q| q.0 > to + len + EPS);
            l.points.retain(|q| q.0 < to - EPS || q.0 > to + len + EPS);
            l.points.extend(s.iter().map(|q| (q.0 + to, q.1)));
            if after {
                if let Some(v) = hold {
                    l.points.push((to + len, v));
                }
            }
            l.points.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
    }
    for mut m in markers {
        m.id = p.new_id();
        m.beat = m.beat - start + to;
        p.markers.push(m);
    }
    p.markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    for mut l in lyrics {
        l.id = p.new_id();
        l.beat = l.beat - start + to;
        p.lyrics.push(l);
    }
    p.lyrics.sort_by(|a, b| {
        a.beat
            .total_cmp(&b.beat)
            .then(a.kind.cmp_key().cmp(&b.kind.cmp_key()))
    });
    for mut q in parts {
        let old = q.id;
        q.id = p.new_id();
        q.name = free_name(&p.parts, &q.name);
        q.start = q.start - start + to;
        q.end = q.end - start + to;
        // The copy morphs in like its original (Live).
        if let Some(mut sc) = p.scene(old).cloned() {
            sc.part = q.id;
            p.scenes.push(sc);
        }
        // A copy of a linked part is linked too (1.5.0), with the same
        // automation points (not the held values copying put at its
        // edges).
        let set = crate::links::set_of(p, old);
        if set != 0 {
            p.links.push((q.id, set));
            linked.push((old, q.id));
        }
        p.parts.push(q);
    }
    p.parts.sort_by(|a, b| a.start.total_cmp(&b.start));
    // Tempo and meter: the copy's own, then what was at `to` again.
    if !tempo_in.is_empty() || (bpm_s - bpm_to).abs() > 1e-9 {
        p.time.tempo.retain(|t| (t.beat - to).abs() > EPS);
        p.time.tempo.push(TempoPoint {
            beat: to,
            bpm: bpm_s,
            ramp: ramp_start,
        });
        for t in &tempo_in {
            p.time.tempo.push(TempoPoint {
                beat: t.beat - start + to,
                bpm: t.bpm,
                ramp: t.ramp,
            });
        }
        if !p
            .time
            .tempo
            .iter()
            .any(|t| (t.beat - (to + len)).abs() <= EPS)
        {
            p.time.tempo.push(TempoPoint {
                beat: to + len,
                bpm: bpm_to,
                ramp: false,
            });
        }
    }
    if !meter_in.is_empty() || met_s != met_to {
        p.time.meter.retain(|m| (m.beat - to).abs() > EPS);
        p.time.meter.push(MeterPoint {
            beat: to,
            num: met_s.0,
            den: met_s.1,
        });
        for m in &meter_in {
            p.time.meter.push(MeterPoint {
                beat: m.beat - start + to,
                ..*m
            });
        }
        if !p
            .time
            .meter
            .iter()
            .any(|m| (m.beat - (to + len)).abs() <= EPS)
        {
            p.time.meter.push(MeterPoint {
                beat: to + len,
                num: met_to.0,
                den: met_to.1,
            });
        }
    }
    tidy_time(&mut p.time);
    for (a, b) in linked {
        let src = p.parts.iter().find(|q| q.id == a).cloned();
        let to = p.parts.iter().find(|q| q.id == b).cloned();
        if let (Some(src), Some(to)) = (src, to) {
            crate::links::same_lanes(p, &src, &to);
        }
    }
}

/// A part of a song taken with its music to put into another project
/// (1.4.1): the tracks that play in it (their settings, and their clips
/// cut to the range, from 0), its length in beats, the part's name and
/// colour.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Section {
    pub name: String,
    #[serde(default)]
    pub color: u8,
    pub len: f64,
    pub tracks: Vec<Track>,
}

/// The section `start..end` of `p` (every track with clips in it; their
/// automation, sends and routing stay behind: they name things of `p`).
pub fn take_section(p: &Project, start: f64, end: f64, name: &str, color: u8) -> Section {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let mut tracks = Vec::new();
    for t in &p.tracks {
        let mut clips = Vec::new();
        for c in &t.clips {
            let (cs, ce) = (c.start, clip_end(c, &tm));
            if ce <= start + EPS || cs >= end - EPS {
                continue;
            }
            let mut k = (**c).clone();
            if cs < start - EPS {
                k = split_clip(&k, start, 0, &tm).1;
            }
            if clip_end(&k, &tm) > end + EPS {
                k = split_clip(&k, end, 0, &tm).0;
            }
            k.start -= start;
            clips.push(Arc::new(k));
        }
        if clips.is_empty() {
            continue;
        }
        let mut n = (**t).clone();
        n.clips = clips;
        n.automation.clear();
        n.sends.clear();
        n.output = None;
        n.frozen = None;
        n.arm = false;
        n.solo = false;
        n.x.group = None;
        tracks.push(n);
    }
    Section {
        name: name.to_string(),
        color,
        len: (end - start).max(0.0),
        tracks,
    }
}

/// Section `s` (from another project) put in at `to` (a bar line): new
/// time is made for it, its clips go on the tracks of the same name and
/// kind, a copy of its track where there is none, and a part names it.
/// The media files must be in this project already (the engine copies
/// them before).
pub fn paste_section(p: &mut Project, s: &Section, to: f64) {
    if s.len <= EPS || !to.is_finite() {
        return;
    }
    let to = to.max(0.0);
    insert_time(p, to, s.len);
    for st in &s.tracks {
        let here = p
            .tracks
            .iter()
            .position(|t| t.kind == st.kind && t.name.eq_ignore_ascii_case(&st.name));
        let mut clips: Vec<Clip> = st.clips.iter().map(|c| (**c).clone()).collect();
        for c in clips.iter_mut() {
            c.id = p.new_id();
            c.start += to;
        }
        match here {
            Some(i) => {
                let t = Arc::make_mut(&mut p.tracks[i]);
                for c in clips {
                    let at = t.clips.partition_point(|x| x.start <= c.start);
                    t.clips.insert(at, Arc::new(c));
                }
            }
            None => {
                let mut t = st.clone();
                t.id = p.new_id();
                for sl in t.slots_mut() {
                    sl.id = p.new_id();
                }
                t.clips = clips.into_iter().map(Arc::new).collect();
                p.tracks.push(Arc::new(t));
            }
        }
    }
    let id = p.new_id();
    let name = free_name(&p.parts, &s.name);
    p.parts.push(Part {
        id,
        name,
        start: to,
        end: to + s.len,
        hold: true,
        change: Change::Bar,
        fade_ms: 0,
        color: s.color,
    });
    p.parts.sort_by(|a, b| a.start.total_cmp(&b.start));
}

/// Move `start..end` (a section, on bar lines) to `to` (a bar line of the
/// song as it is, outside the section): the section is copied there and
/// taken out where it was, so later things close up. Its parts keep their
/// names, ids and colours (morph scenes stay theirs); a loop on exactly
/// the section goes with it.
pub fn move_time(p: &mut Project, start: f64, end: f64, to: f64) {
    if end <= start + EPS || !start.is_finite() || !end.is_finite() || !to.is_finite() {
        return;
    }
    let to = to.max(0.0);
    if to > start - EPS && to < end + EPS {
        return;
    }
    let len = end - start;
    let mut inside: Vec<Part> = p
        .parts
        .iter()
        .filter(|q| q.start >= start - EPS && q.end <= end + EPS)
        .cloned()
        .collect();
    inside.sort_by(|a, b| a.start.total_cmp(&b.start));
    let looped = (p.looping.start - start).abs() <= EPS && (p.looping.end - end).abs() <= EPS;
    // Part ids are not all from `new_id`: the copies are the ids not seen
    // before.
    let before: Vec<u32> = p.parts.iter().map(|q| q.id).collect();
    copy_time(p, start, end, to);
    let (a, b) = if to <= start {
        (start + len, end + len)
    } else {
        (start, end)
    };
    delete_time(p, a, b);
    let at = if to <= start { to } else { to - len };
    // The copies (new ids, "VERSE 2" names) get the parts' own back.
    let mut copies: Vec<usize> = (0..p.parts.len())
        .filter(|&i| !before.contains(&p.parts[i].id))
        .collect();
    copies.sort_by(|&x, &y| p.parts[x].start.total_cmp(&p.parts[y].start));
    for (i, orig) in copies.into_iter().zip(inside.iter()) {
        let q = &mut p.parts[i];
        q.id = orig.id;
        q.name = orig.name.clone();
    }
    if looped {
        p.looping.start = at;
        p.looping.end = at + len;
    }
    // The copies' scenes went with their ids.
    let ids: Vec<u32> = p.parts.iter().map(|q| q.id).collect();
    p.scenes.retain(|s| ids.contains(&s.part));
}

/// A copy's name no part has yet: "CHORUS" -> "CHORUS 2", or "CHORUS 3"
/// when there is a CHORUS 2 already.
pub fn free_name(parts: &[Part], name: &str) -> String {
    let taken = |n: &str| {
        parts
            .iter()
            .any(|q| q.name.trim().eq_ignore_ascii_case(n.trim()))
    };
    let mut n = next_name(name);
    for _ in 0..999 {
        if !taken(&n) {
            break;
        }
        n = next_name(&n);
    }
    n
}

/// A section played `times` times in a row: copies of it after it (one
/// undo step as a batch).
pub fn repeat_ops(start: f64, end: f64, times: u32) -> Vec<crate::ops::Op> {
    let len = end - start;
    (1..times.max(1))
        .map(|i| crate::ops::Op::CopyTime {
            start,
            end,
            to: start + len * i as f64,
        })
        .collect()
}

/// A copied section put in at `to`: in new time (later things move on),
/// or over what is there (`over`: the same length of song after `to` is
/// replaced, nothing moves).
pub fn paste_ops(start: f64, end: f64, to: f64, over: bool) -> Vec<crate::ops::Op> {
    use crate::ops::Op;
    let len = end - start;
    let mut ops = vec![Op::CopyTime { start, end, to }];
    if over {
        ops.push(Op::DeleteTime {
            start: to + len,
            end: to + 2.0 * len,
        });
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{apply, Op};

    fn midi(start: f64, len: f64, notes: Vec<Note>) -> Clip {
        Clip {
            id: 0,
            start,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                len,
                takes: vec![MidiTake {
                    notes,
                    cc: Vec::new(),
                }],
                looped: None,
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        }
    }

    fn song() -> (Project, u32) {
        let mut p = Project::new("A");
        apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "S".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let t = p.tracks[0].id;
        // Bars 0..2 and a clip across bar 2 (beats 6..10).
        for c in [
            midi(0.0, 8.0, vec![Note(0.0, 1.0, 60, 100, 0)]),
            midi(
                8.0,
                8.0,
                vec![Note(1.0, 1.0, 62, 100, 0), Note(5.0, 1.0, 64, 100, 0)],
            ),
        ] {
            apply(&mut p, &Op::AddClip { track: t, clip: c }).unwrap();
        }
        p.track_mut(t).unwrap().automation.push(Lane {
            target: Target::Volume,
            points: vec![(0.0, -6.0), (16.0, 0.0)],
            on: true,
        });
        p.markers.push(Marker {
            id: 90,
            name: "M".into(),
            beat: 12.0,
            color: None,
        });
        p.parts.push(Part {
            id: 91,
            name: "VERSE".into(),
            start: 0.0,
            end: 8.0,
            hold: false,
            change: Change::Bar,
            fade_ms: 0,
            color: 0,
        });
        p.parts.push(Part {
            id: 92,
            name: "CHORUS".into(),
            start: 8.0,
            end: 16.0,
            hold: false,
            change: Change::Bar,
            fade_ms: 0,
            color: 0,
        });
        (p, t)
    }

    fn starts(p: &Project) -> Vec<f64> {
        p.tracks[0].clips.iter().map(|c| c.start).collect()
    }

    #[test]
    fn lyrics_and_chords_move_with_inserted_deleted_and_copied_bars() {
        let (mut p, _) = song();
        let item = |id, beat, kind, text: &str| LyricItem {
            id,
            beat,
            kind,
            text: text.into(),
            words: Vec::new(),
        };
        p.lyrics = vec![
            item(80, 0.0, LyricKind::Chord, "Am"),
            item(81, 4.0, LyricKind::Lyric, "one"),
            item(82, 8.0, LyricKind::Lyric, "two"),
        ];
        let beats = |p: &Project| -> Vec<(f64, String)> {
            p.lyrics.iter().map(|l| (l.beat, l.text.clone())).collect()
        };
        let mut q = p.clone();
        apply(&mut q, &Op::InsertTime { at: 4.0, len: 4.0 }).unwrap();
        assert_eq!(
            beats(&q),
            vec![
                (0.0, "Am".into()),
                (8.0, "one".into()),
                (12.0, "two".into())
            ]
        );
        let mut q = p.clone();
        apply(
            &mut q,
            &Op::DeleteTime {
                start: 4.0,
                end: 8.0,
            },
        )
        .unwrap();
        assert_eq!(beats(&q), vec![(0.0, "Am".into()), (4.0, "two".into())]);
        // The verse (0..8) copied after itself: its chord and line come
        // along; what was after moves on.
        let mut q = p.clone();
        apply(
            &mut q,
            &Op::CopyTime {
                start: 0.0,
                end: 8.0,
                to: 8.0,
            },
        )
        .unwrap();
        assert_eq!(
            beats(&q),
            vec![
                (0.0, "Am".into()),
                (4.0, "one".into()),
                (8.0, "Am".into()),
                (12.0, "one".into()),
                (16.0, "two".into())
            ]
        );
        assert_eq!(q.lyrics[2].kind, LyricKind::Chord);
        assert_ne!(q.lyrics[2].id, 80);
    }

    #[test]
    fn inserting_bars_moves_everything_later_and_cuts_across() {
        let (mut p, _) = song();
        apply(&mut p, &Op::InsertTime { at: 12.0, len: 4.0 }).unwrap();
        // The clip at 8..16 is cut at 12, its right half moved to 16.
        assert_eq!(starts(&p), vec![0.0, 8.0, 16.0]);
        let r = &p.tracks[0].clips[2];
        assert_eq!(r.midi().unwrap().notes[0].0, 1.0); // was at 13 -> 17
        assert_eq!(p.markers[0].beat, 16.0);
        assert_eq!(p.parts[1].start, 8.0);
        assert_eq!(p.parts[1].end, 20.0);
        // The volume holds across the new bar: -1.5 dB at 12 and 16.
        let l = &p.tracks[0].automation[0];
        assert_eq!(value_at(&l.points, 12.0), Some(-1.5));
        assert_eq!(value_at(&l.points, 16.0), Some(-1.5));
        assert_eq!(value_at(&l.points, 20.0), Some(0.0));
    }

    #[test]
    fn inserting_moves_tempo_meter_loop_and_punch() {
        let (mut p, _) = song();
        p.time.tempo.push(TempoPoint {
            beat: 8.0,
            bpm: 90.0,
            ramp: false,
        });
        p.time.meter.push(MeterPoint {
            beat: 8.0,
            num: 3,
            den: 4,
        });
        p.looping = Range {
            on: true,
            start: 8.0,
            end: 16.0,
        };
        p.punch = Range {
            on: true,
            start: 0.0,
            end: 12.0,
        };
        insert_time(&mut p, 4.0, 4.0);
        assert_eq!(p.time.tempo[0].beat, 0.0);
        assert_eq!(p.time.tempo[1].beat, 12.0);
        assert_eq!(p.time.meter[1].beat, 12.0);
        assert_eq!((p.looping.start, p.looping.end), (12.0, 20.0));
        assert_eq!((p.punch.start, p.punch.end), (0.0, 16.0));
    }

    #[test]
    fn deleting_bars_takes_out_what_is_inside_and_closes_the_gap() {
        let (mut p, _) = song();
        apply(
            &mut p,
            &Op::DeleteTime {
                start: 4.0,
                end: 12.0,
            },
        )
        .unwrap();
        // 0..8 keeps 0..4, 8..16 keeps 12..16 now at 4.
        assert_eq!(starts(&p), vec![0.0, 4.0]);
        let r = &p.tracks[0].clips[1];
        assert_eq!(r.midi().unwrap().notes.len(), 1);
        assert_eq!(r.midi().unwrap().notes[0].0, 1.0); // was at 13
                                                       // The marker at 12 (the end edge) stays, now at 4.
        assert_eq!(p.markers[0].beat, 4.0);
    }

    #[test]
    fn deleting_keeps_markers_at_the_end_edge_and_shrinks_parts() {
        let (mut p, _) = song();
        p.markers[0].beat = 14.0;
        delete_time(&mut p, 4.0, 12.0);
        assert_eq!(p.markers[0].beat, 6.0);
        assert_eq!((p.parts[0].start, p.parts[0].end), (0.0, 4.0));
        assert_eq!((p.parts[1].start, p.parts[1].end), (4.0, 8.0));
        let l = &p.tracks[0].automation[0];
        // -6 .. 0 over 16 beats: -4.5 at 4, -1.5 at 12 (now at 4), 0 at 8.
        assert_eq!(value_at(&l.points, 2.0), Some(-5.25));
        assert_eq!(value_at(&l.points, 6.0), Some(-0.75));
        assert_eq!(value_at(&l.points, 8.0), Some(0.0));
        assert!(l.points.iter().any(|q| q.0 == 4.0 && q.1 == -1.5));
    }

    #[test]
    fn deleting_a_tempo_change_inside_keeps_the_tempo_after_it() {
        let (mut p, _) = song();
        p.time.tempo.push(TempoPoint {
            beat: 6.0,
            bpm: 90.0,
            ramp: false,
        });
        delete_time(&mut p, 4.0, 8.0);
        let tm = TempoMap::new(&p.time, p.sample_rate);
        assert_eq!(tm.bpm_at(2.0), 120.0);
        assert_eq!(tm.bpm_at(5.0), 90.0);
        assert_eq!(p.time.tempo.len(), 2);
    }

    #[test]
    fn copying_a_part_makes_verse_2_after_it() {
        let (mut p, _) = song();
        apply(
            &mut p,
            &Op::CopyTime {
                start: 0.0,
                end: 8.0,
                to: 8.0,
            },
        )
        .unwrap();
        assert_eq!(starts(&p), vec![0.0, 8.0, 16.0]);
        let names: Vec<&str> = p.parts.iter().map(|q| q.name.as_str()).collect();
        assert_eq!(names, vec!["VERSE", "VERSE 2", "CHORUS"]);
        assert_eq!((p.parts[1].start, p.parts[1].end), (8.0, 16.0));
        assert_eq!((p.parts[2].start, p.parts[2].end), (16.0, 24.0));
        let copy = &p.tracks[0].clips[1];
        assert_eq!(copy.midi().unwrap().notes[0].2, 60);
        assert_ne!(copy.id, p.tracks[0].clips[0].id);
        // The volume ramp of the verse plays again, then the chorus as before.
        let l = &p.tracks[0].automation[0];
        assert_eq!(value_at(&l.points, 8.0), Some(-6.0));
        assert_eq!(value_at(&l.points, 12.0), Some(-4.5));
        assert_eq!(value_at(&l.points, 16.0), Some(-3.0));
        assert_eq!(value_at(&l.points, 24.0), Some(0.0));
        assert_eq!(p.markers[0].beat, 20.0);
    }

    #[test]
    fn copying_cuts_clips_at_the_range_and_carries_tempo() {
        let (mut p, _) = song();
        p.time.tempo.push(TempoPoint {
            beat: 10.0,
            bpm: 100.0,
            ramp: false,
        });
        copy_time(&mut p, 4.0, 12.0, 16.0);
        let tm = TempoMap::new(&p.time, p.sample_rate);
        // Copy at 16..24: 120 until 22, then 100; after 24 the tempo
        // that was at 16 (100) again.
        assert_eq!(tm.bpm_at(17.0), 120.0);
        assert_eq!(tm.bpm_at(23.0), 100.0);
        assert_eq!(tm.bpm_at(25.0), 100.0);
        // The pieces: 4..8 of the first clip and 8..12 of the second.
        let c: Vec<(f64, f64)> = p.tracks[0]
            .clips
            .iter()
            .map(|c| (c.start, clip_end(c, &tm)))
            .collect();
        assert!(c.contains(&(16.0, 20.0)), "{c:?}");
        assert!(c.contains(&(20.0, 24.0)), "{c:?}");
    }

    #[test]
    fn moving_a_part_moves_the_section_and_keeps_the_part() {
        let (mut p, _) = song();
        p.looping = Range {
            start: 0.0,
            end: 8.0,
            on: true,
        };
        // VERSE (0..8) after CHORUS (8..16).
        apply(
            &mut p,
            &Op::MoveTime {
                start: 0.0,
                end: 8.0,
                to: 16.0,
            },
        )
        .unwrap();
        let names: Vec<(&str, u32, f64, f64)> = p
            .parts
            .iter()
            .map(|q| (q.name.as_str(), q.id, q.start, q.end))
            .collect();
        assert_eq!(
            names,
            vec![("CHORUS", 92, 0.0, 8.0), ("VERSE", 91, 8.0, 16.0)]
        );
        // The verse's note (60) now plays at 8, the chorus's (62) at 1.
        let tm = TempoMap::new(&p.time, p.sample_rate);
        let mut notes: Vec<(f64, u8)> = Vec::new();
        for c in &p.tracks[0].clips {
            for n in &c.midi().unwrap().notes {
                notes.push((c.start + n.0, n.2));
            }
        }
        notes.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(notes, vec![(1.0, 62), (5.0, 64), (8.0, 60)]);
        assert!(p.tracks[0]
            .clips
            .iter()
            .all(|c| clip_end(c, &tm) <= 16.0 + 1e-9));
        // The marker of the chorus (12) went with it to 4; the loop went
        // with the verse.
        assert_eq!(p.markers[0].beat, 4.0);
        assert_eq!((p.looping.start, p.looping.end), (8.0, 16.0));
        // Back again (before the first part): the song as it was.
        apply(
            &mut p,
            &Op::MoveTime {
                start: 8.0,
                end: 16.0,
                to: 0.0,
            },
        )
        .unwrap();
        let names: Vec<&str> = p.parts.iter().map(|q| q.name.as_str()).collect();
        assert_eq!(names, vec!["VERSE", "CHORUS"]);
        assert_eq!(p.markers[0].beat, 12.0);
        // Into itself: nothing.
        let before = p.clone();
        move_time(&mut p, 0.0, 8.0, 4.0);
        assert_eq!(p, before);
    }

    #[test]
    fn a_tempo_ramp_keeps_its_shape_when_parts_move() {
        let (mut p, _) = song();
        // The chorus (8..16) ramps 100 -> 140; 120 before it, 140 after.
        p.time.tempo = vec![
            TempoPoint {
                beat: 0.0,
                bpm: 120.0,
                ramp: false,
            },
            TempoPoint {
                beat: 8.0,
                bpm: 100.0,
                ramp: true,
            },
            TempoPoint {
                beat: 16.0,
                bpm: 140.0,
                ramp: false,
            },
        ];
        // The verse after the chorus: the chorus comes first and still
        // ramps 100 -> 140, then the verse at 120, then 140 again.
        move_time(&mut p, 0.0, 8.0, 16.0);
        let tm = TempoMap::new(&p.time, p.sample_rate);
        assert!((tm.bpm_at(0.0) - 100.0).abs() < 1e-6, "{:?}", p.time.tempo);
        assert!((tm.bpm_at(4.0) - 120.0).abs() < 1e-6, "{:?}", p.time.tempo);
        assert!((tm.bpm_at(7.99) - 139.9).abs() < 0.1, "{:?}", p.time.tempo);
        assert!((tm.bpm_at(8.5) - 120.0).abs() < 1e-6, "{:?}", p.time.tempo);
        assert!((tm.bpm_at(17.0) - 140.0).abs() < 1e-6, "{:?}", p.time.tempo);
        // Copying the chorus after itself: the copy ramps too.
        copy_time(&mut p, 0.0, 8.0, 8.0);
        let tm = TempoMap::new(&p.time, p.sample_rate);
        assert!((tm.bpm_at(12.0) - 120.0).abs() < 1e-6, "{:?}", p.time.tempo);
        assert!((tm.bpm_at(9.0) - 105.0).abs() < 0.1, "{:?}", p.time.tempo);
    }

    #[test]
    fn insert_then_delete_gives_the_song_back() {
        let (p0, _) = song();
        let mut p = p0.clone();
        insert_time(&mut p, 0.0, 8.0);
        delete_time(&mut p, 0.0, 8.0);
        assert_eq!(starts(&p), starts(&p0));
        assert_eq!(p.markers, p0.markers);
        assert_eq!(p.parts, p0.parts);
        assert_eq!(
            value_at(&p.tracks[0].automation[0].points, 10.0),
            value_at(&p0.tracks[0].automation[0].points, 10.0)
        );
    }

    /// A part copied in one project goes into another (1.4.1): onto the
    /// track of the same name, a new track where there is none, its audio
    /// file copied (renamed when the name is taken), a part around it,
    /// later music moved on; one undo step.
    #[test]
    fn a_part_pastes_into_another_project_with_its_audio() {
        let base = std::env::temp_dir().join(format!("nirudaw-sec-{}", std::process::id()));
        let (da, db) = (base.join("a"), base.join("b"));
        for d in [&da, &db] {
            std::fs::create_dir_all(d.join("media")).unwrap();
        }
        std::fs::write(da.join("media/vox.wav"), b"AAAA").unwrap();
        std::fs::write(db.join("media/vox.wav"), b"BBBB").unwrap();
        let (mut a, s_id) = song();
        apply(
            &mut a,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: "VOX".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let vox = a.tracks[1].id;
        let mut ac = midi(0.0, 4.0, Vec::new());
        ac.data = ClipData::Audio {
            frames: 48000,
            takes: vec![AudioTake {
                file: "media/vox.wav".into(),
                src: 0,
            }],
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        };
        apply(
            &mut a,
            &Op::AddClip {
                track: vox,
                clip: ac,
            },
        )
        .unwrap();
        let _ = s_id;
        let mut sec = take_section(&a, 0.0, 8.0, "VERSE", 3);
        assert_eq!(sec.tracks.len(), 2);
        assert!(sec.tracks.iter().all(|t| t.automation.is_empty()));
        // B has a track S with a clip at bar 1 and no VOX.
        let (mut b, bs) = song();
        let before = b.track(bs).unwrap().clips.len();
        let later = b.track(bs).unwrap().clips[1].start;
        crate::control::copy_section_media(&da, &db, &mut sec).unwrap();
        let file = match &sec.tracks[1].clips[0].data {
            ClipData::Audio { takes, .. } => takes[0].file.clone(),
            _ => unreachable!(),
        };
        assert_eq!(file, "media/vox-2.wav");
        assert_eq!(std::fs::read(db.join(&file)).unwrap(), b"AAAA");
        assert_eq!(std::fs::read(db.join("media/vox.wav")).unwrap(), b"BBBB");
        let old = b.clone();
        let op = Op::PasteSection {
            section: Box::new(sec),
            to: 8.0,
        };
        apply(&mut b, &op).unwrap();
        let t = b.track(bs).unwrap();
        assert_eq!(t.clips.len(), before + 1);
        assert!(t.clips.iter().any(|c| (c.start - 8.0).abs() < 1e-9));
        assert!((t.clips.last().unwrap().start - (later + 8.0)).abs() < 1e-9);
        let v = b
            .tracks
            .iter()
            .find(|t| t.name == "VOX")
            .expect("new track");
        assert_eq!(v.clips.len(), 1);
        assert!((v.clips[0].start - 8.0).abs() < 1e-9);
        let part = b
            .parts
            .iter()
            .find(|q| q.name.starts_with("VERSE") && q.start > 1.0)
            .unwrap();
        assert_eq!((part.start, part.end, part.color), (8.0, 16.0, 3));
        assert_eq!(op.describe(), "Paste VERSE");
        assert_ne!(b, old);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn audio_clips_are_cut_in_frames() {
        let mut p = Project::new("A");
        apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: "V".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let t = p.tracks[0].id;
        let c = Clip {
            id: 0,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames: 48000 * 4,
                takes: vec![AudioTake {
                    file: "media/a.wav".into(),
                    src: 100,
                }],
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
        };
        apply(&mut p, &Op::AddClip { track: t, clip: c }).unwrap();
        // 120 BPM: 8 beats = 4 s. Take out beats 2..4 (1 s).
        delete_time(&mut p, 2.0, 4.0);
        let cl = &p.tracks[0].clips;
        assert_eq!(cl.len(), 2);
        match (&cl[0].data, &cl[1].data) {
            (
                ClipData::Audio { frames: a, .. },
                ClipData::Audio {
                    frames: b, takes, ..
                },
            ) => {
                assert_eq!(*a, 48000);
                assert_eq!(*b, 48000 * 2);
                assert_eq!(takes[0].src, 100 + 48000 * 2);
            }
            _ => panic!(),
        }
        assert_eq!(cl[1].start, 2.0);
    }

    #[test]
    fn repeat_and_paste_make_whole_sections_in_one_step() {
        // REPEAT x4: the chorus four more times, named on.
        let (mut p, _) = song();
        apply(
            &mut p,
            &Op::Batch {
                ops: repeat_ops(8.0, 16.0, 5),
            },
        )
        .unwrap();
        let parts: Vec<(&str, f64)> = p.parts.iter().map(|q| (q.name.as_str(), q.start)).collect();
        assert_eq!(
            parts,
            vec![
                ("VERSE", 0.0),
                ("CHORUS", 8.0),
                ("CHORUS 2", 16.0),
                ("CHORUS 3", 24.0),
                ("CHORUS 4", 32.0),
                ("CHORUS 5", 40.0)
            ]
        );
        let tm = TempoMap::new(&p.time, p.sample_rate);
        assert_eq!(p.end_beat(&tm), 48.0);
        // Each copy has the chorus notes (62 at 1, 64 at 5 of the part).
        for k in 1..5 {
            let at = 8.0 + 8.0 * k as f64;
            let notes: Vec<(f64, u8)> = p.tracks[0]
                .clips
                .iter()
                .filter(|c| c.start >= at - 1e-9 && c.start < at + 8.0 - 1e-9)
                .flat_map(|c| {
                    c.midi()
                        .unwrap()
                        .notes
                        .iter()
                        .map(move |n| (c.start + n.0 - at, n.2))
                })
                .collect();
            assert_eq!(notes, vec![(1.0, 62), (5.0, 64)], "copy {k}");
        }
        // Paste the verse in before the chorus: later bars move on.
        let (mut p, _) = song();
        apply(
            &mut p,
            &Op::Batch {
                ops: paste_ops(0.0, 8.0, 8.0, false),
            },
        )
        .unwrap();
        let names: Vec<&str> = p.parts.iter().map(|q| q.name.as_str()).collect();
        assert_eq!(names, vec!["VERSE", "VERSE 2", "CHORUS"]);
        assert_eq!(p.markers[0].beat, 20.0);
        // Over the chorus: the song keeps its length, the chorus is gone.
        let (mut p, _) = song();
        apply(
            &mut p,
            &Op::Batch {
                ops: paste_ops(0.0, 8.0, 8.0, true),
            },
        )
        .unwrap();
        let names: Vec<(&str, f64, f64)> = p
            .parts
            .iter()
            .map(|q| (q.name.as_str(), q.start, q.end))
            .collect();
        assert_eq!(names, vec![("VERSE", 0.0, 8.0), ("VERSE 2", 8.0, 16.0)]);
        let tm = TempoMap::new(&p.time, p.sample_rate);
        assert_eq!(p.end_beat(&tm), 16.0);
        let notes: Vec<u8> = p.tracks[0]
            .clips
            .iter()
            .flat_map(|c| c.midi().unwrap().notes.iter().map(|n| n.2))
            .collect();
        assert_eq!(notes, vec![60, 60], "the verse twice, the chorus gone");
        assert!(p.markers.is_empty(), "the chorus's marker went with it");
        let l = &p.tracks[0].automation[0];
        assert_eq!(value_at(&l.points, 8.0), Some(-6.0));
        assert_eq!(value_at(&l.points, 12.0), Some(-4.5));
    }

    #[test]
    fn a_copied_part_morphs_like_its_original_and_moves_leave_no_strays() {
        let (mut p, _) = song();
        p.scenes.push(PartScene {
            part: 92,
            morph_bars: 2,
            snap: None,
        });
        copy_time(&mut p, 8.0, 16.0, 16.0);
        let copy = p.parts.iter().find(|q| q.name == "CHORUS 2").unwrap().id;
        assert_eq!(p.scene(copy).map(|s| s.morph_bars), Some(2));
        assert_eq!(p.scene(92).map(|s| s.morph_bars), Some(2));
        // A move keeps the part's own scene and makes none for its copy.
        let (mut p, _) = song();
        p.scenes.push(PartScene {
            part: 92,
            morph_bars: 4,
            snap: None,
        });
        move_time(&mut p, 8.0, 16.0, 0.0);
        assert_eq!(p.scenes.len(), 1);
        assert_eq!(p.scenes[0].part, 92);
        assert_eq!(p.parts[0].id, 92);
        // A part duplicated at the end of its song stays in the song; the
        // next song moves on.
        let (mut p, _) = song();
        for (id, a, b) in [(1, 0.0, 16.0), (2, 16.0, 32.0)] {
            p.songs.push(Song {
                id,
                name: format!("S{id}"),
                start: a,
                end: b,
                key: String::new(),
                color: 0,
            });
        }
        copy_time(&mut p, 8.0, 16.0, 16.0);
        let songs: Vec<(f64, f64)> = p.songs.iter().map(|s| (s.start, s.end)).collect();
        assert_eq!(songs, vec![(0.0, 24.0), (24.0, 40.0)]);
        // Names stay free: a third copy of the verse is VERSE 3.
        let (mut p, _) = song();
        copy_time(&mut p, 0.0, 8.0, 8.0);
        copy_time(&mut p, 0.0, 8.0, 8.0);
        let mut names: Vec<&str> = p.parts.iter().map(|q| q.name.as_str()).collect();
        names.sort();
        assert_eq!(names, vec!["CHORUS", "VERSE", "VERSE 2", "VERSE 3"]);
    }

    #[test]
    fn names_count_on() {
        assert_eq!(next_name("VERSE"), "VERSE 2");
        assert_eq!(next_name("VERSE 2"), "VERSE 3");
        assert_eq!(next_name(""), "PART 2");
    }
}

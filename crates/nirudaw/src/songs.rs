//! Songs in one project (docs/NIRUDAW.md, "Songs"): a tape-reel session
//! holds several songs side by side on one timeline. Each song is a
//! region (`model::Song`) with its own name and key; its tempo and meter
//! live in the project's tempo map as a change at its start, so a song
//! keeps its tempo when it is moved and the next song keeps its own.
//! Tracks, plugins and the mixer are shared.
//!
//! This module holds the song edits the views send as ops (one undo step
//! each) and what EXPORT ALBUM and Live need from them.
use crate::model::*;
use crate::tempo::TempoMap;

const EPS: f64 = 1e-6;

/// The meters a song's menu offers.
pub const METERS: [(u32, u32); 7] = [(4, 4), (3, 4), (2, 4), (5, 4), (6, 8), (7, 8), (12, 8)];

/// A new song's name: "SONG n" with the first n not taken.
pub fn new_name(songs: &[Song]) -> String {
    (1..)
        .map(|n| format!("SONG {n}"))
        .find(|n| !songs.iter().any(|s| s.name.eq_ignore_ascii_case(n)))
        .unwrap_or_else(|| "SONG".into())
}

/// The tempo the song starts with.
pub fn tempo_of(time: &Time, start: f64) -> f64 {
    let mut bpm = time.tempo.first().map(|p| p.bpm).unwrap_or(120.0);
    for p in &time.tempo {
        if p.beat <= start + EPS {
            bpm = p.bpm;
        }
    }
    bpm
}

/// The meter the song starts with.
pub fn meter_of(time: &Time, start: f64) -> (u32, u32) {
    let mut m = time.meter.first().map(|p| (p.num, p.den)).unwrap_or((4, 4));
    for p in &time.meter {
        if p.beat <= start + EPS {
            m = (p.num, p.den);
        }
    }
    m
}

/// The tempo map with the song `start..end` at `bpm`: a tempo change at
/// its start (replacing one there), and one at its end back to the tempo
/// that played there before, so what follows keeps its tempo. Changes
/// inside the song stay.
pub fn set_tempo(time: &Time, start: f64, end: f64, bpm: f64) -> Time {
    let mut t = time.clone();
    let bpm = bpm.clamp(10.0, 400.0);
    // What played at the end (mid-ramp: the tempo the ramp had reached).
    let after = TempoMap::new(time, 48_000).bpm_at(end);
    let has_end = t.tempo.iter().any(|p| (p.beat - end).abs() < EPS);
    let more = t.tempo.iter().any(|p| p.beat > end + EPS);
    t.tempo.retain(|p| (p.beat - start).abs() >= EPS);
    t.tempo.push(TempoPoint {
        beat: start,
        bpm,
        ramp: false,
    });
    if !has_end && (more || (after - bpm).abs() > 1e-9) && end > start + EPS {
        t.tempo.push(TempoPoint {
            beat: end,
            bpm: after,
            ramp: false,
        });
    }
    t.tempo.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    tidy_tempo(&mut t);
    t
}

/// The time with the song `start..end` in `num/den`: a meter change at
/// its start (replacing one there), and one where the song ends (on the
/// first bar line at or after its end) back to the meter that played
/// there before.
pub fn set_meter(time: &Time, start: f64, end: f64, num: u32, den: u32, rate: u32) -> Time {
    let mut t = time.clone();
    let (num, den) = (num.clamp(1, 32), den.clamp(1, 32));
    let after = meter_of(time, end);
    let has_end = t.meter.iter().any(|p| (p.beat - end).abs() < EPS);
    t.meter.retain(|p| (p.beat - start).abs() >= EPS);
    t.meter.push(MeterPoint {
        beat: start,
        num,
        den,
    });
    t.meter.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    if !has_end && end > start + EPS && after != (num, den) {
        // Back where the song ends: on a bar line of the new meter.
        let tm = TempoMap::new(&t, rate);
        let at = tm.next_bar_line(end - EPS);
        t.meter
            .retain(|p| !(p.beat > start + EPS && p.beat < at - EPS));
        t.meter.push(MeterPoint {
            beat: at,
            num: after.0,
            den: after.1,
        });
        t.meter.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    }
    if t.meter.first().is_none_or(|p| p.beat > EPS) {
        t.meter.insert(
            0,
            MeterPoint {
                beat: 0.0,
                num: 4,
                den: 4,
            },
        );
    }
    t
}

/// Changes that change nothing go (the same tempo as before).
fn tidy_tempo(t: &mut Time) {
    let mut out: Vec<TempoPoint> = Vec::with_capacity(t.tempo.len());
    for p in &t.tempo {
        match out.last() {
            // (A ramp to or from it is a change.)
            Some(q) if (q.bpm - p.bpm).abs() < 1e-9 && !q.ramp && !p.ramp => {}
            _ => out.push(*p),
        }
    }
    if out.is_empty() {
        out.push(TempoPoint {
            beat: 0.0,
            bpm: 120.0,
            ramp: false,
        });
    }
    t.tempo = out;
}

/// A song over the loop range (or None when the loop is empty).
pub fn from_loop(p: &Project) -> Option<Song> {
    let l = &p.looping;
    (l.end > l.start + EPS).then(|| Song {
        id: 0,
        name: new_name(&p.songs),
        start: l.start,
        end: l.end,
        key: String::new(),
        color: p.songs.len() as u8,
    })
}

/// A song over the parts not yet in a song that touch `beat`'s run of
/// parts (parts end to end make one run); with no part at `beat`, every
/// part outside the songs.
pub fn from_parts(p: &Project, beat: f64) -> Option<Song> {
    let free: Vec<&Part> = p
        .parts
        .iter()
        .filter(|q| {
            !p.songs
                .iter()
                .any(|s| q.start < s.end - EPS && q.end > s.start + EPS)
        })
        .collect();
    if free.is_empty() {
        return None;
    }
    // The runs of parts that follow each other without a gap.
    let mut runs: Vec<(f64, f64)> = Vec::new();
    for q in &free {
        match runs.last_mut() {
            Some(r) if q.start <= r.1 + EPS => r.1 = r.1.max(q.end),
            _ => runs.push((q.start, q.end)),
        }
    }
    let (start, end) = runs
        .iter()
        .find(|r| beat >= r.0 - EPS && beat < r.1)
        .copied()
        .unwrap_or((runs[0].0, runs[runs.len() - 1].1));
    Some(Song {
        id: 0,
        name: new_name(&p.songs),
        start,
        end,
        key: String::new(),
        color: p.songs.len() as u8,
    })
}

/// The songs with `song` added; it is cut so it overlaps none.
pub fn add(songs: &[Song], song: Song) -> Vec<Song> {
    let mut s = song;
    for o in songs {
        if s.start >= o.start - EPS && s.start < o.end - EPS {
            s.start = o.end;
        }
        if o.start > s.start + EPS && o.start < s.end {
            s.end = o.start;
        }
    }
    let mut v = songs.to_vec();
    if s.end > s.start + EPS {
        v.push(s);
    }
    v.sort_by(|a, b| a.start.total_cmp(&b.start));
    v
}

/// Song `id` moved (mode 0), its start (1) or its end (2) moved by `d`
/// beats, kept clear of its neighbours.
pub fn drag(songs: &[Song], id: u32, mode: u8, d: f64) -> Vec<Song> {
    let mut v = songs.to_vec();
    let Some(i) = v.iter().position(|s| s.id == id) else {
        return v;
    };
    let lo = if i > 0 { v[i - 1].end } else { 0.0 };
    let hi = v.get(i + 1).map(|s| s.start).unwrap_or(f64::MAX);
    let s = &mut v[i];
    match mode {
        1 => s.start = (s.start + d).clamp(lo, s.end - 0.25),
        2 => s.end = (s.end + d).clamp(s.start + 0.25, hi),
        _ => {
            let len = s.end - s.start;
            let st = (s.start + d).clamp(lo, (hi - len).max(lo));
            s.start = st;
            s.end = st + len;
        }
    }
    v
}

/// What EXPORT ALBUM writes for each song: the number (from 1), the file
/// stem ("01 Night Drive") and the range in beats.
pub fn album(p: &Project) -> Vec<(usize, String, f64, f64)> {
    p.songs
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let name = crate::export::safe_name(&s.name).replace('_', " ");
            (i + 1, format!("{:02} {name}", i + 1), s.start, s.end)
        })
        .collect()
}

/// The project as song `start..end` renders alone: clips that start at
/// or after its end are left out, so the tail is the song's own ring-out
/// and not the next song.
pub fn alone(p: &Project, end: f64) -> Project {
    let mut q = p.clone();
    for t in q.tracks.iter_mut() {
        if t.clips.iter().any(|c| c.start >= end - EPS) {
            std::sync::Arc::make_mut(t)
                .clips
                .retain(|c| c.start < end - EPS);
        }
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(start: f64, end: f64) -> Song {
        Song {
            id: 1,
            name: "A".into(),
            start,
            end,
            ..Default::default()
        }
    }

    #[test]
    fn a_songs_tempo_starts_with_it_and_the_next_keeps_its_own() {
        let t = Time::default();
        let t = set_tempo(&t, 32.0, 64.0, 90.0);
        assert_eq!(tempo_of(&t, 0.0), 120.0);
        assert_eq!(tempo_of(&t, 32.0), 90.0);
        assert_eq!(tempo_of(&t, 63.0), 90.0);
        assert_eq!(tempo_of(&t, 64.0), 120.0);
        // Again: the change at its start is replaced, not added.
        let t = set_tempo(&t, 32.0, 64.0, 100.0);
        assert_eq!(t.tempo.len(), 3);
        assert_eq!(tempo_of(&t, 40.0), 100.0);
        // Back to 120: changes that change nothing go.
        let t = set_tempo(&t, 32.0, 64.0, 120.0);
        assert_eq!(t.tempo.len(), 1);
    }

    #[test]
    fn a_songs_meter_starts_with_it_and_ends_on_a_bar_line() {
        let t = Time::default();
        let t = set_meter(&t, 16.0, 28.0, 3, 4, 48000);
        assert_eq!(meter_of(&t, 16.0), (3, 4));
        assert_eq!(meter_of(&t, 27.0), (3, 4));
        // 12 beats are four bars of 3/4: back to 4/4 at 28.
        assert_eq!(meter_of(&t, 28.0), (4, 4));
        let t = set_meter(&Time::default(), 16.0, 30.0, 3, 4, 48000);
        // 14 beats: the next 3/4 bar line is 31.
        assert_eq!(meter_of(&t, 30.0), (3, 4));
        assert_eq!(meter_of(&t, 31.0), (4, 4));
    }

    #[test]
    fn songs_are_added_without_overlap_and_dragged_between_neighbours() {
        let v = add(&[], song(0.0, 16.0));
        let mut b = song(8.0, 40.0);
        b.id = 2;
        let v = add(&v, b);
        assert_eq!((v[1].start, v[1].end), (16.0, 40.0));
        let v = drag(&v, 2, 0, -100.0);
        assert_eq!((v[1].start, v[1].end), (16.0, 40.0));
        let v = drag(&v, 1, 2, 100.0);
        assert_eq!(v[0].end, 16.0);
        let v = drag(&v, 2, 1, 4.0);
        assert_eq!(v[1].start, 20.0);
    }

    #[test]
    fn a_song_is_made_from_a_run_of_parts() {
        let mut p = Project::new("T");
        for (i, (a, b)) in [(0.0, 8.0), (8.0, 16.0), (24.0, 32.0)].iter().enumerate() {
            p.parts.push(Part {
                id: i as u32 + 1,
                name: format!("P{i}"),
                start: *a,
                end: *b,
                hold: false,
                change: Change::Bar,
                fade_ms: 0,
                color: 0,
            });
        }
        let s = from_parts(&p, 4.0).unwrap();
        assert_eq!((s.start, s.end), (0.0, 16.0));
        let s = from_parts(&p, 26.0).unwrap();
        assert_eq!((s.start, s.end), (24.0, 32.0));
        p.songs.push(song(0.0, 16.0));
        // Outside every run: all free parts.
        let s = from_parts(&p, 100.0).unwrap();
        assert_eq!((s.start, s.end), (24.0, 32.0));
        assert_eq!(s.name, "SONG 1");
    }

    #[test]
    fn album_names_are_numbered_and_safe() {
        let mut p = Project::new("T");
        p.songs.push(Song {
            name: "Night/Drive".into(),
            ..song(0.0, 4.0)
        });
        p.songs.push(Song {
            name: "Kärlek".into(),
            ..song(4.0, 8.0)
        });
        let a = album(&p);
        assert_eq!(a[0].1, "01 Night Drive");
        assert_eq!(a[1].1, "02 Kärlek");
    }
}

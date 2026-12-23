//! Recording MIDI over a MIDI clip that is already there: as a new clip
//! or take (the default, as before 1.4), MERGE (overdub: the new notes go
//! into the clip, a loop builds up pass by pass) or REPLACE (the notes
//! and controller moves in the time played over go, the new ones come
//! in). Pure functions: the engine turns a recording into Ops here.
use crate::model::{Clip, ClipData, MidiTake, Track};
use crate::ops::Op;
use crate::tempo::TempoMap;

/// `Click::midi_over`: a new clip or take.
pub const NEW: u8 = 0;
/// The new notes merge into the clip under them.
pub const MERGE: u8 = 1;
/// The new notes replace what the clip had in the time played over.
pub const REPLACE: u8 = 2;

/// The settings button's text per mode.
pub const NAMES: [&str; 3] = ["NEW CLIP OR TAKE", "MERGE (OVERDUB)", "REPLACE"];

fn plain_midi(c: &Clip) -> bool {
    matches!(c.data, ClipData::Midi { looped: None, .. }) && c.comp.is_empty()
}

fn midi_len(c: &Clip) -> f64 {
    match &c.data {
        ClipData::Midi { len, .. } => *len,
        _ => 0.0,
    }
}

/// The take a clip plays, to edit.
fn take_mut(c: &mut Clip) -> Option<&mut MidiTake> {
    let k = c.take;
    match &mut c.data {
        ClipData::Midi { takes, .. } => {
            let n = takes.len();
            takes.get_mut(k.min(n.saturating_sub(1)))
        }
        _ => None,
    }
}

/// Remove what `c` plays in `a..b` (absolute beats): notes starting there
/// go, notes held into it end at `a`, controller points there go.
pub fn clear_range(c: &mut Clip, a: f64, b: f64) {
    let s = c.start;
    let (a, b) = (a - s, b - s);
    if let Some(t) = take_mut(c) {
        t.notes.retain(|n| n.0 < a - 1e-9 || n.0 >= b - 1e-9);
        for n in t.notes.iter_mut() {
            if n.0 < a && n.end() > a + 1e-9 {
                n.1 = (a - n.0).max(1e-3);
            }
        }
        for l in t.cc.iter_mut() {
            l.points.retain(|p| p.0 < a - 1e-9 || p.0 >= b - 1e-9);
        }
        t.cc.retain(|l| !l.points.is_empty());
    }
}

/// Merge the notes and controllers of `new` (a recorded clip with one
/// take) into `into`; the clip grows (to bar lines) to hold them.
pub fn merge(into: &mut Clip, new: &Clip, tm: &TempoMap) {
    let Some(src) = new.midi().cloned() else {
        return;
    };
    if new.start < into.start - 1e-9 {
        // The clip starts earlier: what it had moves right in it.
        let d = into.start - new.start;
        if let Some(t) = take_mut(into) {
            for n in t.notes.iter_mut() {
                n.0 += d;
            }
            for l in t.cc.iter_mut() {
                for p in l.points.iter_mut() {
                    p.0 += d;
                }
            }
        }
        if let ClipData::Midi { len, takes, .. } = &mut into.data {
            *len += d;
            // Other takes keep their place in time too.
            let k = into.take.min(takes.len().saturating_sub(1));
            for (i, t) in takes.iter_mut().enumerate() {
                if i != k {
                    for n in t.notes.iter_mut() {
                        n.0 += d;
                    }
                    for l in t.cc.iter_mut() {
                        for p in l.points.iter_mut() {
                            p.0 += d;
                        }
                    }
                }
            }
        }
        into.start = new.start;
    }
    let off = new.start - into.start;
    let end = new.start + midi_len(new);
    if let Some(t) = take_mut(into) {
        for n in &src.notes {
            let mut n = *n;
            n.0 += off;
            t.notes.push(n);
        }
        for l in &src.cc {
            let lane = t.lane_like_mut(l);
            lane.points
                .extend(l.points.iter().map(|p| (p.0 + off, p.1)));
        }
        t.sort();
    }
    let have = into.start + midi_len(into);
    if end > have + 1e-9 {
        let to = if tm.free {
            end.ceil()
        } else {
            tm.next_bar_line(end - 1e-9)
        };
        if let ClipData::Midi { len, .. } = &mut into.data {
            *len = to - into.start;
        }
    }
}

/// The Ops for a MIDI recording `new` on track `t` recorded over `range`
/// (absolute beats) in `mode`; None: add it as a new clip (NEW, or no
/// clip there to merge into or replace in).
pub fn over(t: &Track, new: &Clip, mode: u8, range: (f64, f64), tm: &TempoMap) -> Option<Vec<Op>> {
    if mode == NEW {
        return None;
    }
    let (ns, ne) = (new.start, new.start + midi_len(new));
    let hits: Vec<&Clip> = t
        .clips
        .iter()
        .map(|c| &**c)
        .filter(|c| {
            plain_midi(c) && !c.mute && c.start < ne - 1e-9 && c.start + midi_len(c) > ns + 1e-9
        })
        .collect();
    if hits.is_empty() {
        return None;
    }
    // The clip under the recording's start, else the first one it reaches.
    let target = hits
        .iter()
        .find(|c| c.start <= range.0 + 1e-9 && c.start + midi_len(c) > range.0)
        .or(hits.first())
        .map(|c| c.id)?;
    let mut ops = Vec::new();
    let mut into = None;
    for c in hits {
        let mut c = c.clone();
        if mode == REPLACE {
            clear_range(&mut c, range.0, range.1);
        }
        if c.id == target {
            into = Some(c);
        } else if mode == REPLACE {
            ops.push(Op::SetClip { clip: c });
        }
    }
    let mut into = into?;
    merge(&mut into, new, tm);
    ops.push(Op::SetClip { clip: into });
    Some(ops)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CcLane, Note, Time, TrackKind};
    use std::sync::Arc;

    fn clip(id: u32, start: f64, len: f64, notes: Vec<Note>) -> Clip {
        Clip {
            id,
            start,
            name: String::new(),
            mute: false,
            take: 0,
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            data: ClipData::Midi {
                len,
                looped: None,
                takes: vec![MidiTake {
                    notes,
                    cc: vec![CcLane {
                        cc: 1,
                        key: None,
                        points: vec![(0.5, 0.2), (2.5, 0.9)],
                    }],
                }],
            },
        }
    }

    fn track(c: Clip) -> Track {
        let mut t = Track::new(1, "T", TrackKind::Instrument);
        t.clips.push(Arc::new(c));
        t
    }

    #[test]
    fn merge_adds_notes_and_replace_clears_the_time_played_over() {
        let tm = TempoMap::new(&Time::default(), 48_000);
        let old = clip(
            5,
            4.0,
            4.0,
            vec![Note(0.0, 1.0, 60, 100, 0), Note(2.0, 1.5, 62, 100, 0)],
        );
        let t = track(old);
        // Played over beats 5..7 (absolute): one note at 6.
        let mut new = clip(0, 4.0, 4.0, vec![Note(2.0, 0.5, 67, 90, 0)]);
        if let ClipData::Midi { takes, .. } = &mut new.data {
            takes[0].cc.clear();
        }
        assert!(over(&t, &new, NEW, (5.0, 7.0), &tm).is_none());
        let ops = over(&t, &new, MERGE, (5.0, 7.0), &tm).unwrap();
        let Op::SetClip { clip } = &ops[0] else {
            panic!()
        };
        assert_eq!(clip.id, 5);
        let keys: Vec<u8> = clip.midi().unwrap().notes.iter().map(|n| n.2).collect();
        assert_eq!(keys, vec![60, 62, 67]);
        let ops = over(&t, &new, REPLACE, (5.0, 7.0), &tm).unwrap();
        let Op::SetClip { clip } = &ops[0] else {
            panic!()
        };
        let notes = &clip.midi().unwrap().notes;
        // 60 at 0 is before the range (kept, ends at 1 = beat 5); 62 at 2
        // (beat 6) was played over and is gone.
        assert_eq!(notes.iter().map(|n| n.2).collect::<Vec<_>>(), vec![60, 67]);
        let mw = clip.midi().unwrap().lane(1).unwrap();
        assert_eq!(
            mw.points,
            vec![(0.5, 0.2), (2.5, 0.9)]
                .into_iter()
                .filter(|p| p.0 < 1.0 || p.0 >= 3.0)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_merge_that_starts_before_the_clip_moves_it_earlier() {
        let tm = TempoMap::new(&Time::default(), 48_000);
        let t = track(clip(5, 8.0, 4.0, vec![Note(0.0, 1.0, 60, 100, 0)]));
        let new = clip(
            0,
            4.0,
            8.0,
            vec![Note(0.0, 1.0, 48, 90, 0), Note(7.0, 1.0, 50, 90, 0)],
        );
        let ops = over(&t, &new, MERGE, (4.0, 12.0), &tm).unwrap();
        let Op::SetClip { clip: got } = &ops[0] else {
            panic!()
        };
        assert_eq!(got.start, 4.0);
        assert_eq!(midi_len(got), 8.0);
        let n = &got.midi().unwrap().notes;
        assert_eq!(
            n.iter().map(|n| (n.0, n.2)).collect::<Vec<_>>(),
            vec![(0.0, 48), (4.0, 60), (7.0, 50)]
        );
        // No clip there: a new clip.
        let far = clip(0, 32.0, 4.0, vec![Note(0.0, 1.0, 48, 90, 0)]);
        assert!(over(&t, &far, MERGE, (32.0, 36.0), &tm).is_none());
    }
}

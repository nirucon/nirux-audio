//! Tempo edits that keep audio where it is in time (1.5.0).
//!
//! The model keeps every position in beats. A tempo change therefore moves
//! whatever comes after it in time: MIDI should (notes are music in beats),
//! audio should not (a recording is a moment in time, and its length is
//! already kept in frames). [`retime`] sets a new tempo and meter map and
//! moves each audio clip's start to the beat that is at the same sample as
//! before, together with the automation of audio tracks, so what was
//! recorded still plays at exactly the same samples. MIDI, parts, songs,
//! markers, the loop and the punch range, lyrics and the automation of
//! instrument tracks, buses and the master stay in beats and follow the
//! bars, except lyric lines synced to the singing (SYNC LYRICS, 1.5.2):
//! they stay on it with their words, like the audio. `Op::Retime` applies it; every tempo and meter edit of the UI sends
//! that op (one undo step).
use crate::model::{ClipData, Project, Time, TrackKind};
use crate::tempo::TempoMap;
use std::sync::Arc;

/// Less than this many samples apart counts as the same place: an audio
/// clip before every change keeps its beat bit for bit.
const SAME: f64 = 1e-6;

/// `beat` under `old` moved to the beat at the same sample under `new`,
/// or None when it would not move.
fn moved(old: &TempoMap, new: &TempoMap, beat: f64) -> Option<f64> {
    let s = old.beat_to_sample(beat);
    if (new.beat_to_sample(beat) - s).abs() < SAME {
        return None;
    }
    Some(new.sample_to_beat(s))
}

/// The project with tempo and meter map `time`, its audio kept in time.
pub fn retime(p: &mut Project, time: &Time) {
    let rate = p.sample_rate;
    let old = TempoMap::new(&p.time, rate);
    let new = TempoMap::new(time, rate);
    p.time = time.clone();
    if old == new {
        return;
    }
    for t in p.tracks.iter_mut() {
        let audio_track = t.kind == TrackKind::Audio;
        let clips = t.clips.iter().any(|c| {
            matches!(c.data, ClipData::Audio { .. }) && moved(&old, &new, c.start).is_some()
        });
        let lanes = audio_track
            && t.automation
                .iter()
                .any(|l| l.points.iter().any(|p| moved(&old, &new, p.0).is_some()));
        if !clips && !lanes {
            continue;
        }
        let t = Arc::make_mut(t);
        for c in t.clips.iter_mut() {
            if matches!(c.data, ClipData::Audio { .. }) {
                if let Some(b) = moved(&old, &new, c.start) {
                    Arc::make_mut(c).start = b;
                }
            }
        }
        if audio_track {
            for l in t.automation.iter_mut() {
                for pt in l.points.iter_mut() {
                    if let Some(b) = moved(&old, &new, pt.0) {
                        pt.0 = b;
                    }
                }
            }
        }
        // A map only ever stretches time forward: the order stays, but
        // keep the clips sorted whatever happens.
        t.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    // 1.5.2 integ: a synced lyric line (its words laid on the singing
    // by SYNC LYRICS) stays on the singing like the audio, its words too.
    let mut lyrics = false;
    for l in p.lyrics.iter_mut().filter(|l| !l.words.is_empty()) {
        let line = moved(&old, &new, l.beat);
        let words: Vec<Option<f64>> = l
            .words
            .iter()
            .map(|w| moved(&old, &new, l.beat + w))
            .collect();
        if line.is_none() && words.iter().all(Option::is_none) {
            continue;
        }
        let was = l.beat;
        let b = line.unwrap_or(was);
        for (w, m) in l.words.iter_mut().zip(words) {
            *w = (m.unwrap_or(was + *w) - b).max(0.0);
        }
        l.beat = b;
        lyrics = true;
    }
    if lyrics {
        p.lyrics.sort_by(|a, b| {
            a.beat
                .total_cmp(&b.beat)
                .then(a.kind.cmp_key().cmp(&b.kind.cmp_key()))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AudioExt, AudioTake, Clip, ClipX, Lane, Note, Target, TempoPoint, Track};

    fn audio(id: u32, start: f64) -> Clip {
        Clip {
            id,
            start,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames: 48_000,
                takes: vec![AudioTake {
                    file: "media/a.wav".into(),
                    src: 0,
                }],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: AudioExt::default(),
            },
            color: None,
            comp: Vec::new(),
            x: ClipX::default(),
        }
    }

    fn midi(id: u32, start: f64) -> Clip {
        Clip {
            id,
            start,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                len: 4.0,
                takes: vec![crate::model::MidiTake {
                    notes: vec![Note(0.0, 1.0, 60, 100, 0)],
                    ..Default::default()
                }],
                looped: None,
            },
            color: None,
            comp: Vec::new(),
            x: ClipX::default(),
        }
    }

    #[test]
    fn audio_stays_at_its_sample_and_midi_follows_the_beats() {
        let mut p = Project::new("t");
        let mut a = Track::new(1, "A", TrackKind::Audio);
        a.clips = vec![Arc::new(audio(2, 2.0)), Arc::new(audio(3, 16.0))];
        a.automation.push(Lane {
            target: Target::Volume,
            points: vec![(0.0, 0.0), (16.0, -6.0)],
            on: true,
        });
        let mut s = Track::new(4, "S", TrackKind::Instrument);
        s.clips = vec![Arc::new(midi(5, 16.0))];
        s.automation.push(Lane {
            target: Target::Volume,
            points: vec![(16.0, -6.0)],
            on: true,
        });
        p.tracks = vec![Arc::new(a), Arc::new(s)];
        let old = TempoMap::new(&p.time, 48_000);
        let mut time = p.time.clone();
        time.tempo.push(TempoPoint {
            beat: 8.0,
            bpm: 60.0,
            ramp: false,
        });
        let before = p.clone();
        retime(&mut p, &time);
        let new = TempoMap::new(&p.time, 48_000);
        let (a, s) = (&p.tracks[0], &p.tracks[1]);
        // Before the change: not touched at all (bit for bit).
        assert_eq!(a.clips[0].start.to_bits(), 2.0f64.to_bits());
        assert_eq!(a.automation[0].points[0].0.to_bits(), 0.0f64.to_bits());
        // After it: the same sample as before.
        let s16 = old.beat_to_sample(16.0);
        assert!((new.beat_to_sample(a.clips[1].start) - s16).abs() < 1e-6);
        assert!((a.clips[1].start - 12.0).abs() < 1e-9);
        assert!((a.automation[0].points[1].0 - 12.0).abs() < 1e-9);
        // MIDI and its automation keep their beats.
        assert_eq!(s.clips[0].start, 16.0);
        assert_eq!(s.automation[0].points[0].0, 16.0);
        // The same map again changes nothing.
        let mut q = p.clone();
        retime(&mut q, &time);
        assert_eq!(q, p);
        // And back: where it was.
        let mut r = p.clone();
        retime(&mut r, &before.time);
        assert!((r.tracks[0].clips[1].start - 16.0).abs() < 1e-9);
    }

    #[test]
    fn a_ramp_and_a_meter_change_keep_audio_in_time() {
        let mut p = Project::new("t");
        let mut a = Track::new(1, "A", TrackKind::Audio);
        a.clips = vec![Arc::new(audio(2, 10.0)), Arc::new(audio(3, 40.0))];
        p.tracks = vec![Arc::new(a)];
        let old = TempoMap::new(&p.time, 48_000);
        let mut time = p.time.clone();
        time.tempo[0].ramp = true;
        time.tempo.push(TempoPoint {
            beat: 16.0,
            bpm: 150.0,
            ramp: false,
        });
        time.meter.push(crate::model::MeterPoint {
            beat: 8.0,
            num: 7,
            den: 8,
        });
        retime(&mut p, &time);
        let new = TempoMap::new(&p.time, 48_000);
        for (c, b) in p.tracks[0].clips.iter().zip([10.0, 40.0]) {
            assert!((new.beat_to_sample(c.start) - old.beat_to_sample(b)).abs() < 1e-5);
        }
        // A meter change alone moves nothing in time.
        let mut m = Project::new("m");
        let mut a = Track::new(1, "A", TrackKind::Audio);
        a.clips = vec![Arc::new(audio(2, 10.0))];
        m.tracks = vec![Arc::new(a)];
        let mut time = m.time.clone();
        time.meter.push(crate::model::MeterPoint {
            beat: 4.0,
            num: 3,
            den: 4,
        });
        retime(&mut m, &time);
        assert_eq!(m.tracks[0].clips[0].start, 10.0);
    }
}

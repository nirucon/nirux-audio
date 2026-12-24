//! The clips that grow on screen while recording: the peaks of every
//! armed audio track and the MIDI of the armed instrument tracks, as the
//! engine sends them (`FromEngine::RecLive`).
use crate::ipc::RecLive;
use std::collections::HashMap;

/// One armed audio track's recording so far.
#[derive(Clone, Debug, Default)]
pub struct LiveWave {
    /// The timeline sample of the file's first frame.
    pub start: i64,
    /// Frames per peak.
    pub step: u32,
    pub peaks: Vec<[f32; 2]>,
}

/// The recording in progress (empty when none).
#[derive(Clone, Debug, Default)]
pub struct LiveTakes {
    pub serial: u64,
    pub on: bool,
    pub midi_tracks: Vec<u32>,
    pub waves: HashMap<u32, LiveWave>,
    pub events: Vec<(i64, [u8; 3], usize)>,
    pub pass: usize,
    pub loop_start: Option<i64>,
    pub pass_frame: u64,
    /// Where the clip will start (see `RecLive::clip_from`).
    pub clip_from: Option<i64>,
}

impl LiveTakes {
    /// Take what the engine sent.
    pub fn take(&mut self, l: RecLive) {
        if l.done {
            if l.serial == self.serial {
                *self = LiveTakes {
                    serial: self.serial,
                    ..Default::default()
                };
            }
            return;
        }
        if l.serial != self.serial || !self.on {
            *self = LiveTakes {
                serial: l.serial,
                on: true,
                ..Default::default()
            };
        }
        self.midi_tracks = l.midi_tracks;
        self.pass = l.pass;
        self.loop_start = l.loop_start;
        self.pass_frame = l.pass_frame;
        self.clip_from = l.clip_from;
        for a in l.audio {
            let w = self.waves.entry(a.track).or_default();
            w.start = a.start;
            w.step = a.step.max(1);
            // Peaks arrive in order; a gap (a lost message) is filled
            // with silence so the rest stays where it belongs.
            if a.from > w.peaks.len() {
                w.peaks.resize(a.from, [0.0, 0.0]);
            }
            w.peaks.truncate(a.from);
            w.peaks.extend(a.peaks);
        }
        self.events.extend(l.events);
    }

    /// The span of the current pass of `w` as (timeline sample of its
    /// first peak, the peaks): with a loop, only the pass recording now.
    pub fn span<'a>(&self, w: &'a LiveWave) -> (i64, &'a [[f32; 2]]) {
        match self.loop_start {
            Some(ls) if self.pass > 0 => {
                let i = ((self.pass_frame / w.step as u64) as usize).min(w.peaks.len());
                (ls, &w.peaks[i..])
            }
            _ => {
                // The hidden handle before the clip's start is not drawn:
                // the growing clip starts where the clip will.
                let skip = match self.clip_from {
                    Some(c) if c > w.start => {
                        (((c - w.start) as u64).div_ceil(w.step as u64) as usize).min(w.peaks.len())
                    }
                    _ => 0,
                };
                (
                    w.start + (skip as u64 * w.step as u64) as i64,
                    &w.peaks[skip..],
                )
            }
        }
    }

    /// The notes played so far in the current pass (open notes end at
    /// `now`), in timeline samples: (start, end, key, velocity).
    pub fn notes(&self, now: i64) -> Vec<(i64, i64, u8, u8)> {
        let mut open: [Option<(i64, u8)>; 128] = [None; 128];
        let mut out = Vec::new();
        for &(s, d, pass) in &self.events {
            if pass != self.pass {
                continue;
            }
            let st = d[0] & 0xF0;
            let k = (d[1] & 0x7F) as usize;
            if st == 0x90 && d[2] > 0 {
                if let Some((a, v)) = open[k].take() {
                    out.push((a, s, k as u8, v));
                }
                open[k] = Some((s, d[2]));
            } else if st == 0x80 || st == 0x90 {
                if let Some((a, v)) = open[k].take() {
                    out.push((a, s.max(a + 1), k as u8, v));
                }
            }
        }
        for (k, o) in open.iter().enumerate() {
            if let Some((a, v)) = o {
                out.push((*a, now.max(a + 1), k as u8, *v));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::LiveAudio;

    fn msg(serial: u64, from: usize, n: usize) -> RecLive {
        RecLive {
            serial,
            audio: vec![LiveAudio {
                track: 3,
                start: 100,
                step: 480,
                from,
                peaks: vec![[-0.5, 0.5]; n],
            }],
            ..Default::default()
        }
    }

    /// 1.5.1: the growing clip starts where the clip will (the cursor):
    /// the count-in and round trip before it are not drawn.
    #[test]
    fn the_hidden_handle_is_not_drawn() {
        let mut t = LiveTakes::default();
        let mut m = msg(1, 0, 10);
        m.clip_from = Some(100 + 960);
        t.take(m);
        let w = &t.waves[&3];
        let (s0, p) = t.span(w);
        assert_eq!(s0, 1060);
        assert_eq!(p.len(), 8);
        // Not on a peak boundary: the partial peak goes too.
        t.clip_from = Some(100 + 1000);
        let (s0, p) = t.span(&t.waves[&3]);
        assert_eq!((s0, p.len()), (1540, 7));
        // No cue: from the file's first frame, as before.
        t.clip_from = None;
        assert_eq!(t.span(&t.waves[&3]).1.len(), 10);
    }

    #[test]
    fn peaks_grow_and_a_new_recording_starts_over() {
        let mut t = LiveTakes::default();
        t.take(msg(1, 0, 3));
        t.take(msg(1, 3, 2));
        assert_eq!(t.waves[&3].peaks.len(), 5);
        // A lost message: the gap is silence, the rest in place.
        t.take(msg(1, 8, 1));
        assert_eq!(t.waves[&3].peaks.len(), 9);
        assert_eq!(t.waves[&3].peaks[6], [0.0, 0.0]);
        t.take(msg(2, 0, 1));
        assert_eq!(t.waves[&3].peaks.len(), 1);
        t.take(RecLive {
            serial: 2,
            done: true,
            ..Default::default()
        });
        assert!(!t.on && t.waves.is_empty());
    }

    #[test]
    fn a_loop_shows_only_the_pass_recording_now() {
        let mut t = LiveTakes::default();
        let mut m = msg(1, 0, 10);
        m.loop_start = Some(48_000);
        m.pass = 1;
        m.pass_frame = 480 * 6;
        t.take(m);
        let (s, p) = t.span(&t.waves[&3]);
        assert_eq!((s, p.len()), (48_000, 4));
    }

    #[test]
    fn notes_grow_until_released() {
        let mut t = LiveTakes::default();
        t.take(RecLive {
            serial: 1,
            midi_tracks: vec![2],
            events: vec![
                (10, [0x90, 60, 100], 0),
                (20, [0x90, 64, 90], 0),
                (30, [0x80, 60, 0], 0),
                (40, [0x90, 67, 80], 1),
            ],
            ..Default::default()
        });
        let n = t.notes(50);
        assert_eq!(n, vec![(10, 30, 60, 100), (20, 50, 64, 90)]);
    }
}

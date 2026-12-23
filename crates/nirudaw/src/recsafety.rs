//! Record safety (1.4.1): how much recording time the project's disk has
//! left for the armed inputs, and the clip marks a recording leaves on
//! its takes.
use crate::model::*;
use crate::ops::Op;
use crate::tempo::TempoMap;
use std::path::Path;

/// Below this much recording time the status line warns (seconds).
pub const DISK_WARN_SECS: f32 = 300.0;
/// Below this a recording stops by itself (its files closed and kept)
/// and a new one does not start.
pub const DISK_STOP_SECS: f32 = 10.0;
/// Bytes kept free on top (headers, the project file, peaks).
pub const DISK_RESERVE: u64 = 64 << 20;

/// The free bytes of the disk `dir` is on (what an ordinary user may
/// write). `NIRUDAW_TEST_FREE_BYTES` stands in for the disk in tests.
pub fn free_bytes(dir: &Path) -> Option<u64> {
    if let Some(v) = std::env::var("NIRUDAW_TEST_FREE_BYTES")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        return Some(v);
    }
    use std::os::unix::ffi::OsStrExt;
    let mut d = dir;
    // The project folder may not exist yet: its nearest parent.
    while !d.exists() {
        d = d.parent()?;
    }
    let c = std::ffi::CString::new(d.as_os_str().as_bytes()).ok()?;
    // SAFETY: a valid C string and a zeroed statvfs for the call to fill.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    Some(st.f_bavail as u64 * st.f_frsize as u64)
}

/// Bytes a second the armed audio tracks write (32-bit float files).
pub fn armed_bytes_per_sec(p: &Project, rate: u32) -> u64 {
    p.tracks
        .iter()
        .filter(|t| t.arm && t.kind == TrackKind::Audio)
        .map(|t| if t.stereo() { 2 } else { 1 })
        .sum::<u64>()
        * rate as u64
        * 4
}

/// Seconds of recording `free` bytes hold at `bps` (None: nothing armed).
pub fn free_secs(free: u64, bps: u64) -> Option<f32> {
    (bps > 0).then(|| free.saturating_sub(DISK_RESERVE) as f32 / bps as f32)
}

/// "2 H 14 MIN", "12 MIN", "40 S".
pub fn format_free(secs: f32) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{} H {} MIN", s / 3600, (s % 3600) / 60)
    } else if s >= 120 {
        format!("{} MIN", s / 60)
    } else {
        format!("{s} S")
    }
}

/// Put the clip marks of each recorded file on the take that plays it
/// (`ClipX::info`), in every clip the ops add or set. `marks`: (file,
/// frames of the file). Returns how many takes got marks.
pub fn mark_takes(ops: &mut [Op], marks: &[(String, Vec<u64>)]) -> usize {
    let mut n = 0;
    for op in ops.iter_mut() {
        match op {
            Op::AddClip { clip, .. } | Op::SetClip { clip } => n += mark_clip(clip, marks),
            Op::Batch { ops } => n += mark_takes(ops, marks),
            _ => {}
        }
    }
    n
}

fn mark_clip(c: &mut Clip, marks: &[(String, Vec<u64>)]) -> usize {
    let ClipData::Audio { takes, .. } = &c.data else {
        return 0;
    };
    let mut hit = Vec::new();
    for (k, t) in takes.iter().enumerate() {
        if let Some((_, m)) = marks.iter().find(|(f, m)| *f == t.file && !m.is_empty()) {
            hit.push((k, m.iter().map(|&f| f as f64).collect::<Vec<f64>>()));
        }
    }
    for (k, m) in &hit {
        if c.x.info.len() <= *k {
            c.x.info.resize(k + 1, TakeInfo::default());
        }
        c.x.info[*k].clips = m.clone();
    }
    hit.len()
}

/// The clip marks of the takes that play, on the timeline (beats), in
/// time order: (beat, track id, clip id).
pub fn timeline_marks(p: &Project, tm: &TempoMap) -> Vec<(f64, u32, u32)> {
    let mut out = Vec::new();
    for t in &p.tracks {
        for c in &t.clips {
            let ClipData::Audio { frames, takes, .. } = &c.data else {
                continue;
            };
            let Some(info) = c.x.info.get(c.take) else {
                continue;
            };
            let Some(take) = takes.get(c.take) else {
                continue;
            };
            let s0 = tm.beat_to_sample(c.start);
            for &f in &info.clips {
                let off = f - take.src as f64;
                if off < 0.0 || off >= *frames as f64 {
                    continue;
                }
                out.push((tm.sample_to_beat(s0 + off), t.id, c.id));
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The next clip mark after `beat` (wrapping to the first).
pub fn next_mark(p: &Project, tm: &TempoMap, beat: f64) -> Option<(f64, u32, u32)> {
    let m = timeline_marks(p, tm);
    m.iter().find(|x| x.0 > beat + 1e-6).or(m.first()).copied()
}

// 1.5.0 left: the clip menu's CLIP MARKS row and Alt+Shift+K.
/// The clip mark before `beat` (wrapping to the last).
pub fn prev_mark(p: &Project, tm: &TempoMap, beat: f64) -> Option<(f64, u32, u32)> {
    let m = timeline_marks(p, tm);
    m.iter()
        .rev()
        .find(|x| x.0 < beat - 1e-6)
        .or(m.last())
        .copied()
}

/// The clip marks of clip `clip` (the take that plays) on the timeline
/// (beats), in time order.
pub fn clip_marks(p: &Project, tm: &TempoMap, clip: u32) -> Vec<f64> {
    timeline_marks(p, tm)
        .into_iter()
        .filter(|m| m.2 == clip)
        .map(|m| m.0)
        .collect()
}

/// The mark of `marks` after (`forward`) or before `beat`, round to the
/// first or the last: (its index, its beat).
pub fn step_mark(marks: &[f64], beat: f64, forward: bool) -> Option<(usize, f64)> {
    let found = if forward {
        marks
            .iter()
            .position(|b| *b > beat + 1e-6)
            .or(if marks.is_empty() { None } else { Some(0) })
    } else {
        marks
            .iter()
            .rposition(|b| *b < beat - 1e-6)
            .or(marks.len().checked_sub(1))
    };
    found.map(|i| (i, marks[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio_clip(file: &str, src: u64) -> Clip {
        Clip {
            id: 5,
            start: 4.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames: 96000,
                takes: vec![AudioTake {
                    file: file.into(),
                    src,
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
        }
    }

    #[test]
    fn clip_marks_land_on_the_take_of_their_file() {
        let mut ops = vec![Op::Batch {
            ops: vec![Op::AddClip {
                track: 1,
                clip: audio_clip("media/voc.wav", 0),
            }],
        }];
        let marks = vec![
            ("media/voc.wav".to_string(), vec![4800, 48000]),
            ("media/other.wav".to_string(), vec![1]),
        ];
        assert_eq!(mark_takes(&mut ops, &marks), 1);
        let Op::Batch { ops } = &ops[0] else { panic!() };
        let Op::AddClip { clip, .. } = &ops[0] else {
            panic!()
        };
        assert_eq!(clip.x.info[0].clips, vec![4800.0, 48000.0]);
    }

    #[test]
    fn marks_on_the_timeline_follow_the_clip_and_its_source() {
        let mut p = Project::new("t");
        let mut t = Track::new(1, "VOC", TrackKind::Audio);
        let mut c = audio_clip("media/voc.wav", 24000);
        c.x.info = vec![TakeInfo {
            clips: vec![48000.0, 12000.0],
            ..Default::default()
        }];
        t.clips.push(std::sync::Arc::new(c));
        p.tracks.push(std::sync::Arc::new(t));
        // 120 BPM at 48 kHz: a beat is 24000 frames. 48000 in the file is
        // 24000 into the clip (one beat after its start at beat 4); 12000
        // is before the clip's source and not shown.
        let tm = TempoMap::new(&p.time, 48000);
        let m = timeline_marks(&p, &tm);
        assert_eq!(m.len(), 1);
        assert!((m[0].0 - 5.0).abs() < 1e-9, "{m:?}");
        assert_eq!(next_mark(&p, &tm, 5.5).map(|x| x.0), Some(m[0].0), "wraps");
    }

    #[test]
    fn free_time_reads_in_words() {
        assert_eq!(format_free(8040.0), "2 H 14 MIN");
        assert_eq!(format_free(720.0), "12 MIN");
        assert_eq!(format_free(40.0), "40 S");
        assert_eq!(free_secs(DISK_RESERVE + 48000 * 4, 48000 * 4), Some(1.0));
        assert_eq!(free_secs(1, 0), None);
    }
}

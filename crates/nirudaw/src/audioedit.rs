//! Audio clip editing: true loops, ranges inside a clip, slip, nudge and
//! zero crossings. Everything here works on the model only (no UI, no
//! engine), so the Record and Edit views and the engine share it and the
//! tests can check it without a window.
//!
//! - A looped audio clip keeps one source window (`looped = (len,
//!   phase)`): clip frame `f` plays source frame `src + (f + phase) %
//!   len`. Nothing is copied; the engine plays the repeats as segments.
//! - A range is a span of frames inside one clip (`f0..f1` from the clip
//!   start). Every range edit is one `Op::Batch` (one undo step) of clip
//!   pieces cut with `ops::split_clip`, so no audio file is ever changed.
use crate::engine::media::Media;
use crate::model::{Clip, ClipData};
use crate::ops::{split_clip, Op};
use crate::tempo::TempoMap;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The shortest loop (frames).
pub const MIN_LOOP: u64 = 64;
/// How far a zero crossing is looked for (seconds each way).
pub const ZERO_RADIUS_S: f64 = 0.005;

/// What a range edit does.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RangeEdit {
    /// Cut the clip at both edges of the range.
    Split,
    /// Take the range out and close the gap (the rest moves left).
    Delete,
    /// Take the range out and leave the gap.
    Silence,
    /// Keep only the range.
    Crop,
    /// The range louder or softer by dB.
    Gain(f32),
    /// Fade in over the range (the clip is cut at its start).
    FadeIn,
    /// Fade out over the range (the clip is cut at its end).
    FadeOut,
}

/// Edits the engine does (they read the audio).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RangeFx {
    /// The range's peak to -1 dBFS (like NORMALIZE on a clip).
    Normalize,
    /// The range played backwards (rendered into a new take).
    Reverse,
    /// The range transposed, its length kept (1.4.1; a new take).
    Pitch { semitones: f32 },
    /// The range played at `from_bpm` laid on the tempo map (1.4.1; the
    /// rest of the clip after it moves to its new end).
    Stretch { from_bpm: f32 },
    // 1.10.0 texture
    /// A texture clip effect on the range only (REVERSE REVERB, TAPE STOP
    /// and START, VARISPEED, FREEZE, LOFI; a new take).
    Texture { fx: crate::clipfx::ClipFx },
    // 1.10.0 denoise
    /// The range's noise learned for DENOISE (kept with the project).
    LearnNoise,
}

impl RangeFx {
    pub fn name(&self) -> &'static str {
        match self {
            RangeFx::Normalize => "Normalize the selection",
            RangeFx::Reverse => "Reverse the selection",
            RangeFx::Pitch { .. } => "Pitch the selection",
            RangeFx::Stretch { .. } => "Stretch the selection to the tempo",
            RangeFx::Texture { fx } => match fx {
                crate::clipfx::ClipFx::RevVerb { .. } => "Reverse reverb on the selection",
                crate::clipfx::ClipFx::TapeStop { .. } => "Tape stop on the selection",
                crate::clipfx::ClipFx::TapeStart { .. } => "Tape start on the selection",
                crate::clipfx::ClipFx::Varispeed { .. } => "Varispeed on the selection",
                crate::clipfx::ClipFx::Freeze { .. } => "Freeze the selection",
                crate::clipfx::ClipFx::Lofi(_) => "Lofi on the selection",
                _ => "Process the selection",
            },
            RangeFx::LearnNoise => "Learn noise from the selection",
        }
    }
}

/// A looped audio clip's (source length, phase).
pub fn audio_loop(c: &Clip) -> Option<(u64, u64)> {
    match &c.data {
        ClipData::Audio {
            looped: Some((l, p)),
            ..
        } if *l >= MIN_LOOP && c.comp.is_empty() => Some((*l, *p % *l)),
        _ => None,
    }
}

/// Whether the clip plays its source more than once (or from a phase).
pub fn repeats(c: &Clip) -> bool {
    match (audio_loop(c), &c.data) {
        (Some((l, p)), ClipData::Audio { frames, .. }) => p > 0 || *frames > l,
        _ => false,
    }
}

/// The offset in the source (from the take's `src`) that clip frame `f`
/// plays.
pub fn src_off(c: &Clip, f: u64) -> u64 {
    match audio_loop(c) {
        Some((l, p)) => (f + p) % l,
        None => f,
    }
}

/// The pieces a clip of `frames` plays: (clip frame, length, source
/// offset). One piece unless it loops.
pub fn segments(frames: u64, lp: Option<(u64, u64)>) -> Vec<(u64, u64, u64)> {
    let Some((l, p)) = lp.filter(|x| x.0 >= MIN_LOOP) else {
        return vec![(0, frames, 0)];
    };
    let mut v = Vec::new();
    let mut f = 0;
    while f < frames {
        let ph = (f + p) % l;
        let n = (l - ph).min(frames - f);
        v.push((f, n, ph));
        f += n;
    }
    v
}

/// An audio clip repeated (looped) until `end` frames long; `end` at or
/// under the source length ends the loop. None for MIDI and comps.
pub fn repeat_audio(c: &Clip, end: u64) -> Option<Clip> {
    if !c.comp.is_empty() {
        return None;
    }
    let mut n = c.clone();
    let ClipData::Audio {
        frames,
        looped,
        takes,
        fade_in,
        fade_out,
        ..
    } = &mut n.data
    else {
        return None;
    };
    let (l, p) = looped.unwrap_or((*frames, 0));
    let l = l.max(MIN_LOOP);
    if end <= l && p == 0 {
        *looped = None;
        *frames = end.max(MIN_LOOP).min(l);
    } else if end <= l - p {
        // Shorter than what is left of the source: a plain clip again.
        for t in takes.iter_mut() {
            t.src += p;
        }
        *looped = None;
        *frames = end.max(MIN_LOOP);
    } else {
        *looped = Some((l, p));
        *frames = end.max(MIN_LOOP);
    }
    *fade_in = (*fade_in).min(*frames);
    *fade_out = (*fade_out).min(*frames - *fade_in);
    Some(n)
}

/// The beat of clip frame `f`.
pub fn beat_at(c: &Clip, f: u64, tm: &TempoMap) -> f64 {
    tm.sample_to_beat(tm.beat_to_sample(c.start) + f as f64)
}

/// The frame of the clip at `beat` (may be outside the clip).
pub fn frame_at(c: &Clip, beat: f64, tm: &TempoMap) -> i64 {
    (tm.beat_to_sample(beat) - tm.beat_to_sample(c.start)).round() as i64
}

fn frames_of(c: &Clip) -> u64 {
    match &c.data {
        ClipData::Audio { frames, .. } => *frames,
        _ => 0,
    }
}

/// The clip cut at clip frame `f` (both halves; the right one id 0).
fn cut(c: &Clip, f: u64, tm: &TempoMap) -> (Clip, Clip) {
    split_clip(c, beat_at(c, f, tm), 0, tm)
}

/// The three pieces of `c` around the range `f0..f1` (frames from the
/// clip start): before, the range, after. The first piece keeps the id.
pub fn pieces(c: &Clip, f0: u64, f1: u64, tm: &TempoMap) -> [Option<Clip>; 3] {
    let n = frames_of(c);
    let (f0, f1) = (f0.min(n), f1.min(n).max(f0.min(n)));
    let (left, rest) = if f0 > 0 {
        let (l, r) = cut(c, f0, tm);
        (Some(l), r)
    } else {
        (None, c.clone())
    };
    let rn = frames_of(&rest);
    let (mid, right) = if f1 - f0 < rn {
        let (m, r) = cut(&rest, f1 - f0, tm);
        (m, Some(r))
    } else {
        (rest, None)
    };
    let mut v = [left, Some(mid), right];
    // Pieces of nothing go; the first piece left keeps the clip's id.
    for p in v.iter_mut() {
        if p.as_ref().is_some_and(|x| frames_of(x) == 0) {
            *p = None;
        }
    }
    let mut first = true;
    for p in v.iter_mut().flatten() {
        p.id = if first { c.id } else { 0 };
        first = false;
    }
    v
}

/// The piece of `c` in the range (a copy, id 0), for the clipboard.
pub fn range_clip(c: &Clip, f0: u64, f1: u64, tm: &TempoMap) -> Option<Clip> {
    let [_, mid, _] = pieces(c, f0, f1, tm);
    mid.map(|mut m| {
        m.id = 0;
        m.mute = false;
        m
    })
}

fn put(track: u32, c: Clip, ops: &mut Vec<Op>) {
    if c.id == 0 {
        ops.push(Op::AddClip { track, clip: c });
    } else {
        ops.push(Op::SetClip { clip: c });
    }
}

/// The ops of range edit `e` on clip `c` of track `track` (empty when
/// nothing changes). Put them in one `Op::Batch`.
pub fn range_ops(track: u32, c: &Clip, f0: u64, f1: u64, e: RangeEdit, tm: &TempoMap) -> Vec<Op> {
    let n = frames_of(c);
    let (f0, f1) = (f0.min(n), f1.min(n));
    if f1 <= f0 || n == 0 {
        return Vec::new();
    }
    let mut ops = Vec::new();
    let whole = f0 == 0 && f1 >= n;
    match e {
        RangeEdit::Split => {
            if whole {
                return ops;
            }
            for p in pieces(c, f0, f1, tm).into_iter().flatten() {
                put(track, p, &mut ops);
            }
        }
        RangeEdit::Delete | RangeEdit::Silence => {
            if whole {
                ops.push(Op::RemoveClips { ids: vec![c.id] });
                return ops;
            }
            let [left, _, right] = pieces(c, f0, f1, tm);
            let had_left = left.is_some();
            if let Some(l) = left {
                put(track, l, &mut ops);
            }
            if let Some(mut r) = right {
                if e == RangeEdit::Delete {
                    r.start = beat_at(c, f0, tm);
                }
                if !had_left {
                    r.id = c.id;
                }
                put(track, r, &mut ops);
            }
        }
        RangeEdit::Crop => {
            if whole {
                return ops;
            }
            let [_, mid, _] = pieces(c, f0, f1, tm);
            if let Some(mut m) = mid {
                m.id = c.id;
                ops.push(Op::SetClip { clip: m });
            }
        }
        RangeEdit::Gain(db) => {
            for (k, mut p) in pieces(c, f0, f1, tm).into_iter().enumerate() {
                if let (1, Some(m)) = (k, p.as_mut()) {
                    if let ClipData::Audio { gain_db, .. } = &mut m.data {
                        *gain_db = (*gain_db + db).clamp(-144.0, 24.0);
                    }
                }
                if let Some(p) = p {
                    put(track, p, &mut ops);
                }
            }
        }
        RangeEdit::FadeIn => {
            let (a, mut b) = if f0 > 0 {
                let (l, r) = cut(c, f0, tm);
                (Some(l), r)
            } else {
                (None, c.clone())
            };
            if let ClipData::Audio {
                frames,
                fade_in,
                fade_out,
                ..
            } = &mut b.data
            {
                *fade_in = (f1 - f0).min(*frames);
                *fade_out = (*fade_out).min(*frames - *fade_in);
            }
            match a {
                Some(l) => {
                    put(track, l, &mut ops);
                    put(track, b, &mut ops);
                }
                None => {
                    b.id = c.id;
                    put(track, b, &mut ops);
                }
            }
        }
        RangeEdit::FadeOut => {
            let (mut a, b) = if f1 < n {
                let (l, r) = cut(c, f1, tm);
                (l, Some(r))
            } else {
                (c.clone(), None)
            };
            a.id = c.id;
            if let ClipData::Audio {
                frames,
                fade_in,
                fade_out,
                ..
            } = &mut a.data
            {
                *fade_out = (f1 - f0).min(*frames);
                *fade_in = (*fade_in).min(*frames - *fade_out);
            }
            put(track, a, &mut ops);
            if let Some(b) = b {
                put(track, b, &mut ops);
            }
        }
    }
    ops
}

/// The clip with its contents slipped `d` frames later inside it (the
/// clip stays where it is). `file_len` limits a plain clip to its file.
pub fn slip(c: &Clip, d: i64, file_len: Option<u64>) -> Clip {
    let mut n = c.clone();
    let frames = frames_of(c);
    if let ClipData::Audio {
        takes, looped, ext, ..
    } = &mut n.data
    {
        match looped {
            Some((l, p)) if *l >= MIN_LOOP => {
                *p = ((*p as i64 - d).rem_euclid(*l as i64)) as u64;
            }
            _ => {
                let before = takes.get(c.take).map(|t| t.src);
                for t in takes.iter_mut() {
                    let max = file_len
                        .map(|fl| fl.saturating_sub(frames) as i64)
                        .unwrap_or(i64::MAX);
                    t.src = (t.src as i64 - d).clamp(0, max.max(0)) as u64;
                }
                // The gain envelope rides with the audio (a breath kept
                // down stays on the breath): moved as far as the shown
                // take really moved.
                if let (Some(a), Some(b)) = (before, takes.get(c.take).map(|t| t.src)) {
                    crate::model::shift_env(&mut ext.env, b as i64 - a as i64);
                }
            }
        }
    }
    n
}

/// The nearest frame to `at` (within `radius`) where the signal (all
/// channels summed) crosses zero; `at` when there is none.
pub fn zero_near(m: &Media, at: u64, radius: u64) -> u64 {
    if m.frames < 2 {
        return at;
    }
    let s = |f: u64| -> f32 { (0..m.channels.max(1)).map(|ch| m.sample(f, ch)).sum() };
    let cross = |f: u64| -> bool {
        if f == 0 || f >= m.frames {
            return false;
        }
        let (a, b) = (s(f - 1), s(f));
        b == 0.0 || (a < 0.0) != (b < 0.0)
    };
    for i in 0..=radius {
        if cross(at + i) {
            return at + i;
        }
        if i <= at && cross(at - i) {
            return at - i;
        }
    }
    at
}

/// Clip frame `f` moved to the nearest zero crossing of the take that
/// plays there (within `ZERO_RADIUS_S`), or `f` when the file is missing.
pub fn snap_zero(dir: &Path, c: &Clip, f: u64) -> u64 {
    let Some(t) = c.audio() else {
        return f;
    };
    let Ok(m) = Media::open(&dir.join(&t.file)) else {
        return f;
    };
    let radius = (ZERO_RADIUS_S * m.rate as f64) as u64;
    let src = t.src + src_off(c, f);
    let z = zero_near(&m, src, radius);
    (f as i64 + z as i64 - src as i64).clamp(0, frames_of(c) as i64) as u64
}

/// The peak (0..) of clip frames `f0..f1` of the take that plays.
/// 1.19 export: frames f0..f1 of clip `c` as it plays from `m` (its take,
/// its loop; no gain, no fades), as left and right.
pub fn samples(m: &Media, c: &Clip, f0: u64, f1: u64) -> (Vec<f32>, Vec<f32>) {
    let Some(t) = c.audio() else {
        return (Vec::new(), Vec::new());
    };
    let n = f1.saturating_sub(f0) as usize;
    let mut l = Vec::with_capacity(n);
    let mut r = Vec::with_capacity(n);
    for f in f0..f1 {
        let s = t.src + src_off(c, f);
        l.push(m.sample(s, 0));
        r.push(m.sample(s, if m.channels > 1 { 1 } else { 0 }));
    }
    (l, r)
}

pub fn peak(m: &Media, c: &Clip, f0: u64, f1: u64) -> f32 {
    let Some(t) = c.audio() else {
        return 0.0;
    };
    let mut pk = 0f32;
    for f in f0..f1 {
        let s = t.src + src_off(c, f);
        if s >= m.frames {
            continue;
        }
        for ch in 0..m.channels.max(1) {
            pk = pk.max(m.sample(s, ch).abs());
        }
    }
    pk
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AudioTake;

    fn tm() -> TempoMap {
        TempoMap::new(&crate::model::Time::default(), 48000)
    }

    fn clip(frames: u64) -> Clip {
        Clip {
            id: 7,
            start: 4.0,
            name: "VOC T1".into(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames,
                takes: vec![AudioTake {
                    file: "media/a.wav".into(),
                    src: 1000,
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

    fn parts(ops: &[Op]) -> Vec<(u32, f64, u64, u64, f32)> {
        ops.iter()
            .map(|o| {
                let c = match o {
                    Op::SetClip { clip } | Op::AddClip { clip, .. } => clip,
                    _ => panic!("{o:?}"),
                };
                let ClipData::Audio {
                    frames,
                    takes,
                    gain_db,
                    ..
                } = &c.data
                else {
                    panic!()
                };
                (c.id, c.start, *frames, takes[0].src, *gain_db)
            })
            .collect()
    }

    #[test]
    fn range_edits_cut_the_clip_into_pieces() {
        let tm = tm();
        let c = clip(96000);
        let b = |f: u64| beat_at(&c, f, &tm);
        // Split: three pieces, the first keeps the id, sources follow.
        let ops = range_ops(1, &c, 24000, 48000, RangeEdit::Split, &tm);
        assert_eq!(
            parts(&ops),
            vec![
                (7, 4.0, 24000, 1000, 0.0),
                (0, b(24000), 24000, 25000, 0.0),
                (0, b(48000), 48000, 49000, 0.0)
            ]
        );
        // Delete closes the gap; silence leaves it.
        let ops = range_ops(1, &c, 24000, 48000, RangeEdit::Delete, &tm);
        assert_eq!(
            parts(&ops),
            vec![(7, 4.0, 24000, 1000, 0.0), (0, b(24000), 48000, 49000, 0.0)]
        );
        let ops = range_ops(1, &c, 24000, 48000, RangeEdit::Silence, &tm);
        assert_eq!(parts(&ops)[1].1, b(48000));
        // Delete from the start: the rest keeps the id and moves left.
        let ops = range_ops(1, &c, 0, 48000, RangeEdit::Delete, &tm);
        assert_eq!(parts(&ops), vec![(7, 4.0, 48000, 49000, 0.0)]);
        // Crop and gain.
        let ops = range_ops(1, &c, 24000, 48000, RangeEdit::Crop, &tm);
        assert_eq!(parts(&ops), vec![(7, b(24000), 24000, 25000, 0.0)]);
        let ops = range_ops(1, &c, 24000, 48000, RangeEdit::Gain(-6.0), &tm);
        assert_eq!(parts(&ops)[1].4, -6.0);
        assert_eq!(parts(&ops)[0].4, 0.0);
        // The whole clip deleted: removed.
        let ops = range_ops(1, &c, 0, 96000, RangeEdit::Delete, &tm);
        assert!(matches!(&ops[..], [Op::RemoveClips { ids }] if ids == &vec![7]));
        // Fades over a range.
        let ops = range_ops(1, &c, 24000, 48000, RangeEdit::FadeIn, &tm);
        let Op::AddClip { clip: r, .. } = &ops[1] else {
            panic!()
        };
        assert!(matches!(r.data, ClipData::Audio { fade_in: 24000, .. }));
        let ops = range_ops(1, &c, 24000, 48000, RangeEdit::FadeOut, &tm);
        let Op::SetClip { clip: l } = &ops[0] else {
            panic!()
        };
        assert!(matches!(
            l.data,
            ClipData::Audio {
                fade_out: 24000,
                frames: 48000,
                ..
            }
        ));
        // Nothing selected: nothing happens.
        assert!(range_ops(1, &c, 500, 500, RangeEdit::Delete, &tm).is_empty());
    }

    #[test]
    fn a_looped_clip_plays_its_source_again_without_copies() {
        let c = clip(1000);
        let n = repeat_audio(&c, 3500).unwrap();
        assert_eq!(audio_loop(&n), Some((1000, 0)));
        assert!(repeats(&n));
        let ClipData::Audio { frames, looped, .. } = n.data else {
            panic!()
        };
        assert_eq!(
            segments(frames, looped),
            vec![
                (0, 1000, 0),
                (1000, 1000, 0),
                (2000, 1000, 0),
                (3000, 500, 0)
            ]
        );
        assert_eq!(src_off(&n, 2250), 250);
        // Back to the source length: a plain clip again.
        let o = repeat_audio(&n, 1000).unwrap();
        assert!(matches!(
            o.data,
            ClipData::Audio {
                looped: None,
                frames: 1000,
                ..
            }
        ));
        // A split keeps both halves looping in phase.
        let tm = tm();
        let (l, r) = cut(&n, 1500, &tm);
        assert_eq!(audio_loop(&l), Some((1000, 0)));
        assert_eq!(audio_loop(&r), Some((1000, 500)));
        assert_eq!(src_off(&r, 0), 500);
        assert_eq!(src_off(&r, 600), 100);
        // Slip moves the phase of a loop and the source of a plain clip.
        let s = slip(&n, 100, None);
        assert_eq!(src_off(&s, 0), 900);
        let p = slip(&c, 300, Some(10_000));
        assert_eq!(p.audio().unwrap().src, 700);
        let p = slip(&c, -50_000, Some(10_000));
        assert_eq!(p.audio().unwrap().src, 9000, "never past the file end");
    }

    #[test]
    fn zero_crossings_are_found_near_a_cut() {
        let d = std::env::temp_dir().join(format!("nirudaw-zero-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // 100 Hz: crossings every 240 frames at 48 kHz (and at 0).
        let s: Vec<f32> = (0..4800)
            .map(|i| (i as f32 * 2.0 * std::f32::consts::PI * 100.0 / 48000.0 + 0.3).sin())
            .collect();
        let p = d.join("s.wav");
        crate::engine::media::write_wav_f32(&p, 48000, &[&s]).unwrap();
        let m = Media::open(&p).unwrap();
        let z = zero_near(&m, 1000, 240);
        let (a, b) = (m.sample(z - 1, 0), m.sample(z, 0));
        assert!((a < 0.0) != (b < 0.0), "a sign change at {z}");
        assert!(z.abs_diff(1000) <= 120);
        assert_eq!(zero_near(&m, 1000, 0), 1000, "no radius, no move");
        let _ = std::fs::remove_dir_all(d);
    }

    /// The gain envelope of each piece after a range edit: the points
    /// that fall in it, from its own start, with the value at its edges.
    #[test]
    fn range_edits_carry_the_gain_envelope() {
        let tm = tm();
        let mut c = clip(96000);
        // A breath kept down between 30000 and 40000 (-12 dB), 0 dB around.
        if let ClipData::Audio { ext, .. } = &mut c.data {
            ext.env = vec![(29000, 0.0), (30000, -12.0), (40000, -12.0), (41000, 0.0)];
        }
        let env = |o: &Op| match o {
            Op::SetClip { clip } | Op::AddClip { clip, .. } => {
                crate::model::clip_env(clip).to_vec()
            }
            _ => panic!("{o:?}"),
        };
        let db = |o: &Op, f: u64| crate::model::env_at(&env(o), f);
        // Crop 24000..48000: the dip is at 6000..16000 of the new clip.
        let ops = range_ops(1, &c, 24000, 48000, RangeEdit::Crop, &tm);
        assert_eq!(db(&ops[0], 0), 0.0);
        assert_eq!(db(&ops[0], 6000), -12.0);
        assert_eq!(db(&ops[0], 16000), -12.0);
        assert_eq!(db(&ops[0], 20000), 0.0);
        // Delete 0..35000 (closing the gap): the rest starts inside the dip
        // and rises at 6000.
        let ops = range_ops(1, &c, 0, 35000, RangeEdit::Delete, &tm);
        assert_eq!(db(&ops[0], 0), -12.0);
        assert_eq!(db(&ops[0], 5000), -12.0);
        assert_eq!(db(&ops[0], 6000), 0.0);
        // Silence 10000..20000: the left piece keeps the envelope before 10000,
        // the right piece the dip at 10000..20000 of its own frames.
        let ops = range_ops(1, &c, 10000, 20000, RangeEdit::Silence, &tm);
        assert_eq!(ops.len(), 2);
        assert_eq!(db(&ops[1], 10000), -12.0);
        assert_eq!(db(&ops[1], 25000), 0.0);
        // Cut/copy: the clipboard piece has the dip too.
        let piece = range_clip(&c, 25000, 45000, &tm).unwrap();
        assert_eq!(
            crate::model::env_at(crate::model::clip_env(&piece), 5000),
            -12.0
        );
        assert_eq!(
            crate::model::env_at(crate::model::clip_env(&piece), 18000),
            0.0
        );
        // Reversed: the piece's envelope is mirrored.
        let mut e = crate::model::clip_env(&piece).to_vec();
        crate::model::mirror_env(&mut e, 20000);
        assert_eq!(crate::model::env_at(&e, 20000 - 5000), -12.0);
        assert_eq!(crate::model::env_at(&e, 1000), 0.0);
        assert!(e.windows(2).all(|w| w[0].0 < w[1].0));
        // Slip 500 frames later (the take starts at 1000 in its file): the
        // dip moves with the audio.
        let s = slip(&c, 500, None);
        let se = crate::model::clip_env(&s);
        assert_eq!(crate::model::env_at(se, 30500), -12.0);
        assert_eq!(crate::model::env_at(se, 40500), -12.0);
        assert_eq!(crate::model::env_at(se, 41600), 0.0);
    }
}

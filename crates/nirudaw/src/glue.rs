//! 1.6.2 snap: GLUE, GLUE TO RANGE and EXTEND TO RANGE.
//!
//! A glue makes one clip of several on a track: from the first start to
//! the last end (GLUE), or exactly over a time range, empty space
//! included (GLUE TO RANGE). MIDI clips are merged as their notes play
//! (loops and comps written out), audio clips are rendered into a new
//! file as they play: clip gain, fades, the gain envelope, channel
//! options, comps, loops and the crossfades between them, so the glued
//! clip sounds exactly like what it replaces. Ctrl+Z brings the clips
//! back (one undo step); their recordings stay in the project's media.

use crate::engine::media::Media;
use crate::model::*;
use crate::ops::{split_clip, Op};
use crate::tempo::TempoMap;
use std::sync::Arc;

/// One track's glue: the clips it replaces, the pieces of them outside a
/// range that stay as they are, the parts that make the glued clip, and
/// where it starts and ends (None: at the end of its parts).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub track: u32,
    pub remove: Vec<u32>,
    pub keep: Vec<Clip>,
    pub parts: Vec<Clip>,
    pub start: f64,
    pub end: Option<f64>,
    pub midi: bool,
}

impl Plan {
    /// The glued clip's end (beats).
    pub fn end_beat(&self, tm: &TempoMap) -> f64 {
        self.end.unwrap_or_else(|| {
            self.parts
                .iter()
                .map(|c| clip_end(c, tm))
                .fold(self.start, f64::max)
        })
    }
}

fn tempo(p: &Project) -> TempoMap {
    TempoMap::new(&p.time, p.sample_rate)
}

/// GLUE: per track, the selected clips (two or more) from the first start
/// to the last end.
pub fn plans_selected(p: &Project, ids: &[u32]) -> Vec<Plan> {
    let mut out = Vec::new();
    for t in &p.tracks {
        let mut parts: Vec<Clip> = t
            .clips
            .iter()
            .filter(|c| ids.contains(&c.id))
            .map(|c| (**c).clone())
            .collect();
        if parts.len() < 2 {
            continue;
        }
        parts.sort_by(|a, b| a.start.total_cmp(&b.start));
        out.push(Plan {
            track: t.id,
            remove: parts.iter().map(|c| c.id).collect(),
            keep: Vec::new(),
            start: parts[0].start,
            end: None,
            midi: parts[0].is_midi(),
            parts,
        });
    }
    out
}

/// GLUE TO RANGE: on each of `tracks`, the clips that reach into
/// `b0..b1` become one clip spanning exactly the range; what lies outside
/// the range stays as it was. A track with no clip in the range is left
/// alone.
pub fn plans_range(p: &Project, tracks: &[u32], b0: f64, b1: f64) -> Vec<Plan> {
    let tm = tempo(p);
    let (b0, b1) = (b0.min(b1).max(0.0), b0.max(b1));
    let mut out = Vec::new();
    if b1 - b0 < 1e-6 {
        return out;
    }
    let mut rid = p
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter().map(|c| c.id))
        .max()
        .unwrap_or(0)
        + 1_000_000;
    for t in p.tracks.iter().filter(|t| tracks.contains(&t.id)) {
        let hit: Vec<&Arc<Clip>> = t
            .clips
            .iter()
            .filter(|c| c.start < b1 - 1e-9 && clip_end(c, &tm) > b0 + 1e-9)
            .collect();
        if hit.is_empty() {
            continue;
        }
        let mut keep = Vec::new();
        let mut parts = Vec::new();
        for c in &hit {
            let mut mid = (***c).clone();
            if mid.start < b0 - 1e-9 {
                rid += 1;
                let (l, r) = split_clip(&mid, b0, rid, &tm);
                keep.push(l);
                mid = r;
            }
            if clip_end(&mid, &tm) > b1 + 1e-9 {
                rid += 1;
                let (l, r) = split_clip(&mid, b1, rid, &tm);
                keep.push(r);
                mid = l;
            }
            parts.push(mid);
        }
        parts.sort_by(|a, b| a.start.total_cmp(&b.start));
        out.push(Plan {
            track: t.id,
            remove: hit.iter().map(|c| c.id).collect(),
            keep,
            midi: parts[0].is_midi(),
            parts,
            start: b0,
            end: Some(b1),
        });
    }
    out
}

/// The glued MIDI clip of a plan (no render): every part's notes as they
/// play, from the plan's start.
pub fn midi_clip(plan: &Plan, tm: &TempoMap) -> Clip {
    let start = plan.start;
    let len = (plan.end_beat(tm) - start).max(1.0 / 64.0);
    let mut take = MidiTake::default();
    for c in plan.parts.iter().filter(|c| !c.mute) {
        if let Some(m) = c.played_midi() {
            let off = c.start - start;
            take.notes.extend(
                m.notes
                    .iter()
                    .map(|n| Note(n.0 + off, n.1, n.2, n.3, n.4))
                    .filter(|n| n.0 >= -1e-9 && n.0 < len - 1e-9),
            );
            for l in &m.cc {
                let dst = take.lane_like_mut(l);
                dst.points
                    .extend(l.points.iter().map(|&(b, v)| (b + off, v)));
            }
        }
    }
    take.sort();
    let first = &plan.parts[0];
    Clip {
        color: first.color,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: first.name.clone(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            looped: None,
            len,
            takes: vec![take],
        },
    }
}

/// The audio a plan's parts play, as the engine plays them, from the
/// plan's start: (start sample, left, right; `right` empty when both
/// sides are the same).
pub fn render_audio(
    p: &Project,
    plan: &Plan,
    media: &mut dyn FnMut(&str) -> Option<Arc<Media>>,
    progress: &mut dyn FnMut(f32),
) -> Result<(i64, Vec<Vec<f32>>), String> {
    let tm = tempo(p);
    let Some(track) = p.track(plan.track) else {
        return Err("the track is gone".into());
    };
    let mut t = (**track).clone();
    t.clips = plan
        .parts
        .iter()
        .filter(|c| !c.is_midi())
        .map(|c| Arc::new(c.clone()))
        .collect();
    let mut audio = Vec::new();
    for c in t.clips.iter().filter(|c| !c.mute) {
        crate::engine::program::audio_pclips(c, &tm, media, &mut audio);
    }
    crate::engine::program::track_xfades(&t, p, &tm, &mut audio);
    let s0 = tm.beat_to_sample(plan.start).round() as i64;
    let s1 = match plan.end {
        Some(b) => tm.beat_to_sample(b).round() as i64,
        None => audio.iter().map(|c| c.end()).max().unwrap_or(s0),
    };
    let n = (s1 - s0).max(1) as usize;
    if n as f64 > crate::clipfx::MAX_MINUTES * 60.0 * tm.rate {
        return Err("the glued clip would be too long".into());
    }
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let total = audio.len().max(1);
    for (i, c) in audio.iter().enumerate() {
        let a = (c.start - s0).max(0);
        let b = (c.end() - s0).min(n as i64);
        for k in a..b {
            let f = (s0 + k - c.start) as u64;
            let e = c.env(f);
            let (x, y) = c.frame(c.src + f);
            l[k as usize] += x * e;
            r[k as usize] += y * e;
        }
        progress((i + 1) as f32 / total as f32);
    }
    if l == r {
        Ok((s0, vec![l]))
    } else {
        Ok((s0, vec![l, r]))
    }
}

/// The glued audio clip for a rendered file.
pub fn audio_clip(plan: &Plan, file: String, frames: u64, start: f64) -> Clip {
    let first = &plan.parts[0];
    Clip {
        color: first.color,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: first.name.clone(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames,
            takes: vec![AudioTake { file, src: 0 }],
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    }
}

/// The ops that put a glued clip in place of the plan's clips (in one
/// batch with the other tracks' for one undo step).
pub fn ops(plan: &Plan, glued: Clip) -> Vec<Op> {
    let mut v = vec![Op::RemoveClips {
        ids: plan.remove.clone(),
    }];
    for k in &plan.keep {
        v.push(Op::AddClip {
            track: plan.track,
            clip: k.clone(),
        });
    }
    v.push(Op::AddClip {
        track: plan.track,
        clip: glued,
    });
    v
}

/// EXTEND TO RANGE without a render: a MIDI clip grows to `b0..b1`
/// (its notes stay where they play), an audio clip only to the right
/// while nothing fades out at its end. None: it needs a render (GLUE TO
/// RANGE on the clip).
pub fn extend_plain(c: &Clip, b0: f64, b1: f64, tm: &TempoMap) -> Option<Clip> {
    let end = clip_end(c, tm);
    let (ns, ne) = (b0.min(c.start), b1.max(end));
    let mut n = c.clone();
    match &mut n.data {
        ClipData::Midi { len, takes, looped } => {
            if looped.is_some() && ns < c.start - 1e-9 {
                // A loop keeps its phase: grow it to the right only, or
                // write it out first.
                crate::model::unloop(&mut n);
                return extend_plain(&n, b0, b1, tm);
            }
            let off = c.start - ns;
            if off > 1e-12 {
                for t in takes.iter_mut() {
                    for note in t.notes.iter_mut() {
                        note.0 += off;
                    }
                    for l in t.cc.iter_mut() {
                        for pt in l.points.iter_mut() {
                            pt.0 += off;
                        }
                    }
                }
                for (o, _) in n.comp.iter_mut().skip(1) {
                    *o += off;
                }
            }
            *len = ne - ns;
            n.start = ns;
            Some(n)
        }
        ClipData::Audio {
            frames, fade_out, ..
        } => {
            if ns < c.start - 1e-9 || *fade_out > 0 {
                return None;
            }
            let s = tm.beat_to_sample(c.start).round();
            *frames = (tm.beat_to_sample(ne) - s).round().max(*frames as f64) as u64;
            Some(n)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::media::write_wav_f32;
    use std::collections::HashMap;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nirudaw-glue-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("media")).unwrap();
        d
    }

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                (s >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect()
    }

    fn audio(file: &str, start: f64, frames: u64, src: u64) -> Clip {
        Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start,
            name: "GTR".into(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames,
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
        }
    }

    fn project(clips: Vec<Clip>) -> (Project, u32) {
        let mut p = Project::new("glue");
        p.master.limiter = false;
        crate::ops::apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: "A".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let id = p.tracks.last().unwrap().id;
        for c in clips {
            crate::ops::apply(&mut p, &Op::AddClip { track: id, clip: c }).unwrap();
        }
        (p, id)
    }

    fn media_of(dir: &std::path::Path) -> impl FnMut(&str) -> Option<Arc<Media>> + '_ {
        let mut cache: HashMap<String, Arc<Media>> = HashMap::new();
        move |f: &str| {
            if let Some(m) = cache.get(f) {
                return Some(m.clone());
            }
            let m = Arc::new(Media::open(&dir.join(f)).ok()?);
            cache.insert(f.to_string(), m.clone());
            Some(m)
        }
    }

    #[test]
    fn a_glued_audio_render_is_the_sum_the_clips_play() {
        let d = tmp("sum");
        write_wav_f32(&d.join("media/a.wav"), 48000, &[&noise(60000, 3)]).unwrap();
        write_wav_f32(
            &d.join("media/b.wav"),
            48000,
            &[&noise(40000, 5), &noise(40000, 9)],
        )
        .unwrap();
        let mut c1 = audio("media/a.wav", 0.25, 20000, 1000);
        if let ClipData::Audio {
            fade_in,
            fade_out,
            gain_db,
            ext,
            ..
        } = &mut c1.data
        {
            *fade_in = 800;
            *fade_out = 1200;
            *gain_db = -3.5;
            ext.env = vec![(0, 0.0), (10000, -12.0), (19000, 2.0)];
        }
        let mut c2 = audio("media/b.wav", 1.5, 30000, 0);
        if let ClipData::Audio { ext, .. } = &mut c2.data {
            ext.stereo = 4;
            ext.flip = true;
        }
        let (p, track) = project(vec![c1, c2]);
        let ids: Vec<u32> = p.track(track).unwrap().clips.iter().map(|c| c.id).collect();
        let plans = plans_selected(&p, &ids);
        assert_eq!(plans.len(), 1);
        let (s0, ch) = render_audio(&p, &plans[0], &mut media_of(&d), &mut |_| {}).unwrap();
        assert_eq!(ch.len(), 2);
        // Played by the engine, sample by sample.
        let tm = tempo(&p);
        let mut eng = Vec::new();
        let mut mo = media_of(&d);
        for c in &p.track(track).unwrap().clips {
            crate::engine::program::audio_pclips(c, &tm, &mut mo, &mut eng);
        }
        crate::engine::program::track_xfades(p.track(track).unwrap(), &p, &tm, &mut eng);
        let n = ch[0].len();
        let mut want = (vec![0.0f32; n], vec![0.0f32; n]);
        for c in &eng {
            for f in 0..c.frames {
                let k = c.start + f as i64 - s0;
                if (0..n as i64).contains(&k) {
                    let (x, y) = c.frame(c.src + f);
                    let e = c.env(f);
                    want.0[k as usize] += x * e;
                    want.1[k as usize] += y * e;
                }
            }
        }
        assert_eq!(ch[0], want.0);
        assert_eq!(ch[1], want.1);
        assert_eq!(s0, tm.beat_to_sample(0.25).round() as i64);
        drop(mo);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn glue_to_range_keeps_what_lies_outside_and_pads_the_rest() {
        let (p, track) = project(vec![
            audio("media/a.wav", 0.0, 48000, 0),
            audio("media/a.wav", 6.0, 24000, 0),
        ]);
        let plans = plans_range(&p, &[track], 1.0, 12.0);
        assert_eq!(plans.len(), 1);
        let pl = &plans[0];
        assert_eq!(pl.remove.len(), 2);
        // The first clip's first beat stays.
        assert_eq!(pl.keep.len(), 1);
        assert_eq!(pl.keep[0].start, 0.0);
        assert_eq!(pl.parts[0].start, 1.0);
        let tm = tempo(&p);
        assert!((pl.end_beat(&tm) - 12.0).abs() < 1e-9);
        // No clip in the range: nothing.
        assert!(plans_range(&p, &[track], 20.0, 24.0).is_empty());
    }

    #[test]
    fn midi_glue_and_extend() {
        let mut p = Project::new("m");
        crate::ops::apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "S".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let t = p.tracks.last().unwrap().id;
        let mk = |start: f64, len: f64, note: u8| Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start,
            name: "S".into(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len,
                takes: vec![MidiTake {
                    notes: vec![Note(0.0, 0.5, note, 100, 0)],
                    cc: vec![],
                }],
            },
        };
        for c in [mk(4.0, 2.0, 60), mk(10.0, 2.0, 62)] {
            crate::ops::apply(&mut p, &Op::AddClip { track: t, clip: c }).unwrap();
        }
        let tm = tempo(&p);
        let plans = plans_range(&p, &[t], 0.0, 16.0);
        let g = midi_clip(&plans[0], &tm);
        assert_eq!(g.start, 0.0);
        let ClipData::Midi { len, takes, .. } = &g.data else {
            panic!()
        };
        assert_eq!(*len, 16.0);
        let starts: Vec<f64> = takes[0].notes.iter().map(|n| n.0).collect();
        assert_eq!(starts, vec![4.0, 10.0]);
        // EXTEND TO RANGE on the first: the note stays at beat 4.
        let c = p.tracks.last().unwrap().clips[0].clone();
        let e = extend_plain(&c, 0.0, 8.0, &tm).unwrap();
        assert_eq!(e.start, 0.0);
        let ClipData::Midi { len, takes, .. } = &e.data else {
            panic!()
        };
        assert_eq!(*len, 8.0);
        assert_eq!(takes[0].notes[0].0, 4.0);
        // Audio to the left needs a render.
        let a = audio("media/a.wav", 4.0, 4800, 0);
        assert!(extend_plain(&a, 0.0, 8.0, &tm).is_none());
        let r = extend_plain(&a, 4.0, 8.0, &tm).unwrap();
        let ClipData::Audio { frames, .. } = &r.data else {
            panic!()
        };
        assert_eq!(*frames, 96000);
    }
}

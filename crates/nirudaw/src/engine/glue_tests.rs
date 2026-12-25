//! 1.6.2 snap: a glued clip plays exactly what the clips it replaces
//! played, through the whole engine (track fader, pan, master).
use super::host::render;
use super::media::{write_wav_f32, Media};
use super::tests::{audio_clip, op, tmp};
use crate::model::*;
use crate::ops::Op;
use std::collections::HashMap;
use std::sync::Arc;

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            (s >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        })
        .collect()
}

/// Glue `plans` the way the engine does: render, write the file, put
/// the glued clip in place.
fn glued(p: &Project, dir: &std::path::Path, plans: Vec<crate::glue::Plan>) -> Project {
    let tm = crate::tempo::TempoMap::new(&p.time, p.sample_rate);
    let mut cache: HashMap<String, Arc<Media>> = HashMap::new();
    let mut media = |f: &str| {
        if let Some(m) = cache.get(f) {
            return Some(m.clone());
        }
        let m = Arc::new(Media::open(&dir.join(f)).ok()?);
        cache.insert(f.to_string(), m.clone());
        Some(m)
    };
    let mut q = p.clone();
    let mut ops = Vec::new();
    for (k, plan) in plans.iter().enumerate() {
        let (s0, ch) = crate::glue::render_audio(p, plan, &mut media, &mut |_| {}).unwrap();
        let file = format!("media/glued-{k}.wav");
        let refs: Vec<&[f32]> = ch.iter().map(|c| c.as_slice()).collect();
        write_wav_f32(&dir.join(&file), p.sample_rate, &refs).unwrap();
        let len = ch[0].len() as u64;
        ops.extend(crate::glue::ops(
            plan,
            crate::glue::audio_clip(plan, file, len, tm.sample_to_beat(s0 as f64)),
        ));
    }
    op(&mut q, Op::Batch { ops });
    q
}

fn project(dir: &std::path::Path) -> (Project, u32) {
    write_wav_f32(&dir.join("media/a.wav"), 48000, &[&noise(80_000, 11)]).unwrap();
    write_wav_f32(
        &dir.join("media/b.wav"),
        48000,
        &[&noise(50_000, 13), &noise(50_000, 17)],
    )
    .unwrap();
    let mut p = Project::new("glue");
    p.master.limiter = false;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "GTR".into(),
            plugin: None,
            index: None,
        },
    );
    let t = p.tracks[0].id;
    let mut c1 = audio_clip("media/a.wav", 0.5, 30_000);
    if let ClipData::Audio {
        takes,
        fade_in,
        fade_out,
        gain_db,
        ext,
        ..
    } = &mut c1.data
    {
        takes[0].src = 2000;
        *fade_in = 900;
        *fade_out = 1500;
        *gain_db = -4.0;
        ext.env = vec![(0, -2.0), (12_000, -14.0), (25_000, 1.5)];
    }
    // A gap, then a stereo clip with its sides swapped and flipped.
    let mut c2 = audio_clip("media/b.wav", 3.0, 40_000);
    if let ClipData::Audio { ext, gain_db, .. } = &mut c2.data {
        ext.stereo = 4;
        ext.flip = true;
        *gain_db = 2.0;
    }
    op(&mut p, Op::AddClip { track: t, clip: c1 });
    op(&mut p, Op::AddClip { track: t, clip: c2 });
    // The fader and pan move it all after the glue as before.
    op(
        &mut p,
        Op::SetLane {
            track: t,
            lane: Lane {
                target: Target::Volume,
                points: vec![(0.0, 0.0), (4.0, -9.0)],
                on: true,
            },
        },
    );
    (p, t)
}

fn max_diff(a: &(Vec<f32>, Vec<f32>), b: &(Vec<f32>, Vec<f32>)) -> f32 {
    a.0.iter()
        .zip(&b.0)
        .chain(a.1.iter().zip(&b.1))
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_glued_audio_clip_sounds_like_the_clips_it_replaces() {
    let d = tmp("glue");
    let (p, t) = project(&d);
    let ids: Vec<u32> = p.tracks[0].clips.iter().map(|c| c.id).collect();
    let plans = crate::glue::plans_selected(&p, &ids);
    assert_eq!(plans.len(), 1);
    let q = glued(&p, &d, plans);
    assert_eq!(q.track(t).unwrap().clips.len(), 1, "one clip now");
    let a = render(&p, &d, 48000.0, 0, 130_000, 256);
    let b = render(&q, &d, 48000.0, 0, 130_000, 256);
    assert!(a.0.iter().any(|v| v.abs() > 0.01));
    let diff = max_diff(&a, &b);
    assert!(diff < 1e-6, "the glued clip differs by {diff}");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn glue_to_range_pads_with_silence_and_keeps_the_outside() {
    let d = tmp("gluerange");
    let (p, t) = project(&d);
    // From inside the first clip to well past the second (empty space).
    let plans = crate::glue::plans_range(&p, &[t], 1.0, 9.0);
    assert_eq!(plans.len(), 1);
    let q = glued(&p, &d, plans);
    let tr = q.track(t).unwrap();
    assert_eq!(
        tr.clips.len(),
        2,
        "the piece before the range and the glued clip"
    );
    let tm = crate::tempo::TempoMap::new(&q.time, q.sample_rate);
    let g = tr
        .clips
        .iter()
        .find(|c| (c.start - 1.0).abs() < 1e-9)
        .unwrap();
    assert!(
        (clip_end(g, &tm) - 9.0).abs() < 1e-6,
        "spans the range exactly"
    );
    let a = render(&p, &d, 48000.0, 0, 230_000, 256);
    let b = render(&q, &d, 48000.0, 0, 230_000, 256);
    let diff = max_diff(&a, &b);
    assert!(diff < 1e-6, "glue to range differs by {diff}");
    let _ = std::fs::remove_dir_all(d);
}

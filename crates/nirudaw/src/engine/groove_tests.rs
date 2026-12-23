//! 1.5.0 QUANTIZE AUDIO through the engine: a grouped pair of mics
//! quantized from one clip lands on the grid, keeps the delay between the
//! mics to the sample, does not click at the joins, and one undo brings
//! the project back as it was.
use super::host::render;
use super::media::write_wav_f32;
use super::tests::tmp;
use crate::groove::{hits, moves, quantize_ops, slices, zero_before, Quant};
use crate::groups::{expand, group_ops, GroupCmd};
use crate::model::*;
use crate::ops::{apply, History, Op, TrackField};
use crate::tempo::TempoMap;

const RATE: u32 = 48_000;

fn hit(len: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..len)
        .map(|k| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let n = ((s >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 2.0;
            let t = k as f32 / RATE as f32;
            amp * (-t * 30.0).exp()
                * ((t * 180.0 * std::f32::consts::TAU).sin() + (-t * 400.0).exp() * n * 0.5)
        })
        .collect()
}

fn hits_at(n: usize, at: &[usize]) -> Vec<f32> {
    let mut x = vec![0.0f32; n];
    for (i, a) in at.iter().enumerate() {
        for (k, v) in hit(RATE as usize, 0.5, i as u32 + 3).iter().enumerate() {
            if a + k < n {
                x[a + k] += v;
            }
        }
    }
    x
}

fn aclip(file: &str, frames: u64) -> Clip {
    Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start: 0.0,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames,
            takes: vec![AudioTake {
                file: file.into(),
                src: 0,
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

fn op(p: &mut Project, o: Op) {
    apply(p, &o).unwrap_or_else(|e| panic!("{o:?}: {e}"));
}

/// Kick in and kick out: the out mic hears it 37 samples later, softer.
fn grouped(xfades: bool, d: &std::path::Path, n: usize, at: &[usize]) -> (Project, [u32; 2]) {
    let di = hits_at(n, at);
    let mut mic = vec![0.0f32; n];
    for k in 37..n {
        mic[k] = 0.7 * di[k - 37];
    }
    write_wav_f32(&d.join("media/in.wav"), RATE, &[&di]).unwrap();
    write_wav_f32(&d.join("media/out.wav"), RATE, &[&mic]).unwrap();
    let mut p = Project::new("q");
    p.master.limiter = false;
    p.xfades = xfades;
    let mut ids = [0; 2];
    for (k, name) in ["KICK IN", "KICK OUT"].iter().enumerate() {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: (*name).into(),
                plugin: None,
                index: None,
            },
        );
        ids[k] = p.tracks.last().unwrap().id;
    }
    for o in group_ops(&p, ids[0], GroupCmd::WithNext) {
        op(&mut p, o);
    }
    for (k, f) in ["media/in.wav", "media/out.wav"].iter().enumerate() {
        op(
            &mut p,
            Op::AddClip {
                track: ids[k],
                clip: aclip(f, n as u64),
            },
        );
    }
    (p, ids)
}

fn solo(p: &Project, keep: u32) -> Project {
    let mut q = p.clone();
    for id in q.tracks.iter().map(|t| t.id).collect::<Vec<_>>() {
        op(
            &mut q,
            Op::SetTrack {
                id,
                field: TrackField::Mute(id != keep),
            },
        );
    }
    q
}

/// The lag (within +-200) where `b` matches `a` best.
fn lag(a: &[f32], b: &[f32]) -> i64 {
    let mut best = (f64::MIN, 0);
    for l in -200i64..=200 {
        let mut s = 0.0f64;
        for i in 200..a.len() - 200 {
            s += a[i] as f64 * b[(i as i64 + l) as usize] as f64;
        }
        if s > best.0 {
            best = (s, l);
        }
    }
    best.1
}

fn d2max(v: &[f32]) -> f32 {
    v.windows(3)
        .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
        .fold(0.0f32, f32::max)
}

#[test]
fn a_quantized_group_lands_on_the_grid_in_phase_without_clicks() {
    for xfades in [false, true] {
        let d = tmp("quant");
        // 120 BPM: a 16th is 6000 samples; hits up to 14 ms off.
        let n = 6000 * 20;
        let lines: Vec<usize> = (1..=8).map(|k| k * 12_000).collect();
        let offs = [480i64, -600, 300, -672, 576, -240, 120, -432];
        let at: Vec<usize> = lines
            .iter()
            .zip(offs)
            .map(|(l, o)| (*l as i64 + o) as usize)
            .collect();
        let (p, [a, b]) = grouped(xfades, &d, n, &at);
        let tm = TempoMap::new(&p.time, RATE);
        let x = hits_at(n, &at);
        let atk = hits(&x, RATE, 0.5, 60.0, &[]);
        assert_eq!(atk.len(), 8, "{atk:?}");
        let cuts: Vec<u64> = atk
            .iter()
            .map(|s| zero_before(&x, (*s as usize).saturating_sub(48), 48) as u64)
            .collect();
        let q = Quant::default();
        let mv = moves(&atk, 0.0, &tm, &q);
        let sl = slices(n as u64, &atk, &cuts, &mv, q.xf);
        let lead = p.track(a).unwrap().clips[0].clone();
        let one = quantize_ops(a, &lead, &sl, &tm).expect("an op");
        // The group: the same edit on the out mic, one undo step.
        let ops = expand(&p, one);
        assert_eq!(ops.len(), 1);
        let mut h = History::default();
        let mut q2 = p.clone();
        h.apply(&mut q2, &ops[0]).unwrap();
        let (ca, cb) = (&q2.track(a).unwrap().clips, &q2.track(b).unwrap().clips);
        assert_eq!(ca.len(), sl.len());
        assert_eq!(cb.len(), ca.len(), "the out mic is sliced the same");
        for (x, y) in ca.iter().zip(cb.iter()) {
            assert!((x.start - y.start).abs() < 1e-9);
            assert_eq!(x.audio().unwrap().src, y.audio().unwrap().src);
            let (ClipData::Audio { frames: fa, .. }, ClipData::Audio { frames: fb, .. }) =
                (&x.data, &y.data)
            else {
                panic!()
            };
            assert_eq!(fa, fb);
        }
        // Rendered: on the grid, the mics still 37 samples apart.
        let ra = render(&solo(&q2, a), &d, RATE as f32, 0, n, 256).0;
        let rb = render(&solo(&q2, b), &d, RATE as f32, 0, n, 256).0;
        let got = hits(&ra, RATE, 0.5, 60.0, &[]);
        assert_eq!(got.len(), 8, "{got:?}");
        for (g, l) in got.iter().zip(&lines) {
            assert!(
                (*g as i64 - *l as i64).abs() <= 48,
                "{g} vs {l} (xfades {xfades})"
            );
        }
        assert_eq!(lag(&ra, &rb), 37, "the phase between the mics");
        // No clicks at the joins: the curvature stays the source's.
        let src = d2max(&render(&solo(&p, a), &d, RATE as f32, 0, n, 256).0);
        for s in &sl[1..] {
            let j = (s.at.max(2) as usize).min(n - 2);
            let r = &ra[j - 2..(j + s.fade_in as usize + 3).min(n)];
            assert!(d2max(r) <= src * 1.05, "{} vs {src}", d2max(r));
        }
        // One undo: the project as it was, to the bit.
        h.undo(&mut q2);
        assert_eq!(q2, p);
        let _ = std::fs::remove_dir_all(&d);
    }
}

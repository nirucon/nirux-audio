//! Tape-style punch recording (1.4.1). A punch over an audio clip becomes
//! a new take on that clip, lined up in time, and the clip's comp plays
//! old, new, old with a crossfade centred on each punch point (record
//! handles: the whole pass is kept in the file, so there is sound on both
//! sides of every boundary). Where the punch range has no clip, the take
//! becomes a clip of its own that fades in and out over the same length.
//!
//! Nothing here touches the engine: `punch_ops` turns one recorded file
//! into Ops, `place` moves a boundary to a better spot (smart placement).
//! Tracks of one edit group get the same boundaries (the caller sums
//! their audio into one window before `place`), so the cut is
//! sample-identical across the group.
use crate::model::*;
use crate::ops::Op;
use crate::tempo::TempoMap;

/// How far smart placement may move a boundary (ms).
pub const SMART_MS: f64 = 80.0;
/// The analysis context either side of the search window (ms).
const CONTEXT_MS: f64 = 300.0;

/// One recorded pass of a track: the take's file and the timeline sample
/// of its frame 0 (`fs`, may be negative: the file began before the
/// timeline), its length in frames. A loop recording has one pass per
/// round, each with its own `fs` (the same file).
#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    pub fs: i64,
    pub n: u64,
}

/// The Ops that put a punch recording on track `t`: for each range (in,
/// out timeline samples, the boundaries already placed) every audio clip
/// under it gets the passes as new takes (time-aligned), comped in over
/// the range with crossfades of `xf_ms`; the parts of a range with no
/// clip become clips of their own. `rel` is the file. One `Op::SetClip`
/// per clip changed, one `Op::AddClip` per new clip (the caller batches
/// them into one undo step).
pub fn punch_ops(
    t: &Track,
    tm: &TempoMap,
    rel: &str,
    passes: &[Pass],
    ranges: &[(i64, i64)],
    xf_ms: f32,
) -> Vec<Op> {
    if passes.is_empty() || ranges.is_empty() {
        return Vec::new();
    }
    let rate = tm.rate;
    let xf = ((xf_ms as f64 / 1000.0) * rate).round().max(2.0) as i64;
    let h = xf / 2;
    // The clips as they become: (model id or None for a new one, clip).
    let mut work: Vec<(Option<u32>, Clip)> = t
        .clips
        .iter()
        .filter(|c| !c.mute)
        .filter(|c| matches!(&c.data, ClipData::Audio { looped: None, .. }))
        .map(|c| (Some(c.id), (**c).clone()))
        .collect();
    let mut touched: Vec<usize> = Vec::new();
    let mut new_clips: Vec<Clip> = Vec::new();
    let latest_fs = passes.iter().map(|p| p.fs).max().unwrap_or(0);
    let earliest_end = passes.iter().map(|p| p.fs + p.n as i64).min().unwrap_or(0);
    for &(a0, b0) in ranges {
        // Inside what every pass recorded, with room for the crossfades.
        let a = a0.max(latest_fs + h);
        let b = b0.min(earliest_end - h);
        if b - a < xf.max(1) {
            continue;
        }
        let mut covered: Vec<(i64, i64)> = Vec::new();
        let mut i = 0;
        // The pieces split off in this range are done already.
        let n0 = work.len();
        while i < n0 {
            let (cs, ce) = extent(&work[i].1, tm);
            if ce <= a || cs >= b {
                i += 1;
                continue;
            }
            let mut idx = i;
            // The file must reach back to the clip's start for the take
            // to line up: a clip that starts earlier is split where the
            // file begins (the left keeps playing as it did).
            if cs < latest_fs {
                let at = tm.sample_to_beat(latest_fs as f64);
                let (l, r) = crate::ops::split_clip(&work[i].1, at, 0, tm);
                work[i].1 = l;
                if !touched.contains(&i) {
                    touched.push(i);
                }
                work.push((None, r));
                idx = work.len() - 1;
            }
            let c = &mut work[idx].1;
            let (cs, ce) = extent(c, tm);
            let (pa, pb) = (a.max(cs), b.min(ce));
            covered.push((pa, pb));
            add_takes(c, rel, passes, cs);
            let newest = c.takes() - 1;
            let (ua, ub) = ((pa - cs) as f64, (pb - cs) as f64);
            crate::comp::swipe(c, ua, ub, newest);
            crate::comp::upgrade(c);
            for u in [ua, ub] {
                if crate::comp::boundaries(c)
                    .iter()
                    .any(|x| (x - u).abs() < 0.5)
                    && (xf_ms - crate::comp::XF_DEFAULT_MS).abs() > 1e-3
                {
                    crate::comp::set_xf(c, u, xf_ms, crate::comp::XF_DEFAULT_CURVE);
                }
            }
            if !touched.contains(&idx) {
                touched.push(idx);
            }
            i += 1;
        }
        // The rest of the range: clips of their own.
        covered.sort();
        let mut gaps = Vec::new();
        let mut x = a;
        for (ca, cb) in covered {
            if ca > x {
                gaps.push((x, ca));
            }
            x = x.max(cb);
        }
        if x < b {
            gaps.push((x, b));
        }
        for (g0, g1) in gaps {
            // A punch edge into silence fades over the crossfade, centred;
            // an edge against a clip meets it sample to sample.
            let hl = if g0 == a { h } else { 0 };
            let hr = if g1 == b { xf - h } else { 0 };
            let (s, e) = (g0 - hl, g1 + hr);
            let mut c = Clip {
                id: 0,
                start: tm.sample_to_beat(s as f64),
                name: "punch".into(),
                mute: false,
                take: 0,
                data: ClipData::Audio {
                    frames: (e - s) as u64,
                    takes: Vec::new(),
                    fade_in: (2 * hl) as u64,
                    fade_out: (2 * hr) as u64,
                    gain_db: 0.0,
                    fade_curve: 1,
                    looped: None,
                    ext: Default::default(),
                },
                color: None,
                comp: Vec::new(),
                x: Default::default(),
            };
            // The beat rounds: the clip starts where that beat plays.
            let cs = tm.beat_to_sample(c.start).round() as i64;
            add_takes(&mut c, rel, passes, cs);
            c.take = c.takes().saturating_sub(1);
            c.x.v = 1;
            new_clips.push(c);
        }
    }
    let mut ops = Vec::new();
    touched.sort();
    for i in touched {
        let (id, c) = &work[i];
        match id {
            Some(_) => ops.push(Op::SetClip { clip: c.clone() }),
            None => ops.push(Op::AddClip {
                track: t.id,
                clip: c.clone(),
            }),
        }
    }
    for c in new_clips {
        ops.push(Op::AddClip {
            track: t.id,
            clip: c,
        });
    }
    ops
}

/// A clip's timeline extent in samples.
pub fn extent(c: &Clip, tm: &TempoMap) -> (i64, i64) {
    let cs = tm.beat_to_sample(c.start).round() as i64;
    let n = match &c.data {
        ClipData::Audio { frames, .. } => *frames as i64,
        ClipData::Midi { len, .. } => (tm.beat_to_sample(c.start + len)).round() as i64 - cs,
    };
    (cs, cs + n)
}

/// The passes as takes of `c` (which starts at timeline sample `cs`).
fn add_takes(c: &mut Clip, rel: &str, passes: &[Pass], cs: i64) {
    if let ClipData::Audio { takes, .. } = &mut c.data {
        for p in passes {
            takes.push(AudioTake {
                file: rel.to_string(),
                src: (cs - p.fs).max(0) as u64,
            });
        }
    }
}

/// Smart placement: where a boundary at the middle of the windows goes.
/// `old` is what plays there now, `new` the take punched in (mono, the
/// group summed), both centred on the boundary and `SMART_MS` +
/// `CONTEXT_MS` either side. A punch in (`punch_in`) is moved to just
/// before an attack of the new take, a punch out to just before an attack
/// of the old one, so a note's start is never crossfaded; without an
/// attack near it goes to the quietest point if that is clearly quieter.
/// `half_xf` is half the crossfade (samples). The offset from the middle.
pub fn place(old: &[f32], new: &[f32], rate: u32, punch_in: bool, half_xf: usize) -> i64 {
    let n = old.len().min(new.len());
    if n < 64 {
        return 0;
    }
    let mid = n / 2;
    let w = ((SMART_MS / 1000.0) * rate as f64) as usize;
    let w = w.min(mid.saturating_sub(half_xf + 1));
    let lead = half_xf + (rate as usize / 500); // the crossfade + 2 ms
                                                // An attack near the boundary in the take that comes in after it.
    let src = if punch_in { new } else { old };
    let feat = crate::audiotools::analyze(&[src[..n].to_vec()], rate, &mut |_| {});
    let rms_at = |s: usize, ms: f64| -> f32 {
        let k = ((ms / 1000.0) * rate as f64) as usize;
        let (a, b) = (s.min(n), (s + k).min(n));
        if b <= a {
            return -180.0;
        }
        let e: f64 = src[a..b]
            .iter()
            .map(|x| (*x as f64) * (*x as f64))
            .sum::<f64>()
            / (b - a) as f64;
        (10.0 * e.max(1e-18).log10()) as f32
    };
    let ten = (rate as usize) / 100;
    let mut best: Option<i64> = None;
    let ms1 = (rate as usize / 1000).max(1);
    // The onsets the 1.4 transient detection finds, and where the level
    // jumps 12 dB over the 20 ms before it (a millisecond grid): the flux
    // misses an attack after silence when the window is short.
    let env: Vec<f32> = (0..n / ms1)
        .map(|j| {
            let x = &src[j * ms1..(j + 1) * ms1];
            (x.iter().map(|v| v * v).sum::<f32>() / ms1 as f32).sqrt()
        })
        .collect();
    let mut cands: Vec<u64> = crate::audiotools::transients(&feat, 0.5, 30.0);
    let mut j = 20;
    while j < env.len() {
        let before = env[j - 20..j].iter().copied().fold(0.0f32, f32::max);
        if env[j] > 1e-3 && env[j] >= before * 4.0 {
            cands.push((j * ms1) as u64);
            j += 30;
        } else {
            j += 1;
        }
    }
    for o in cands {
        // The flux window is 21 ms wide: the attack itself is the first
        // millisecond near it that reaches within 12 dB of the sound
        // after it.
        let o = o as usize;
        let post = rms_at(o + ms1, 10.0);
        let from = o.saturating_sub(25 * ms1);
        let o = (from..(o + 5 * ms1).min(n))
            .step_by(ms1 / 4 + 1)
            .find(|&p| rms_at(p, 1.0) >= post - 12.0)
            .unwrap_or(o);
        if o + w < mid || o > mid + w {
            continue;
        }
        // A real attack: clearly louder after it than before.
        let before = rms_at(o.saturating_sub(ten), 10.0);
        let after = rms_at(o, 10.0);
        if after - before < 6.0 || after < -60.0 {
            continue;
        }
        let at = o as i64 - lead as i64 - mid as i64;
        if at.unsigned_abs() as usize > w {
            continue;
        }
        if best.is_none_or(|b: i64| at.abs() < b.abs()) {
            best = Some(at);
        }
    }
    if let Some(b) = best {
        return b;
    }
    // Else the quietest place (both takes together), if clearly quieter.
    let e = |s: usize| -> f64 {
        let (a, b) = (
            s.saturating_sub(half_xf.max(16)),
            (s + half_xf.max(16)).min(n),
        );
        (a..b)
            .map(|i| (old[i] as f64).powi(2) + (new[i] as f64).powi(2))
            .sum::<f64>()
            / (b - a).max(1) as f64
    };
    let here = e(mid);
    let step = (rate as usize / 1000).max(1);
    let mut q = (here, 0i64);
    let mut s = mid - w;
    while s <= mid + w {
        let v = e(s);
        // A little nearer wins a tie.
        let d = (s as i64 - mid as i64).abs();
        if v < q.0 * 0.999 || (v <= q.0 && d < q.1.abs()) {
            q = (v, s as i64 - mid as i64);
        }
        s += step;
    }
    // Half the energy (3 dB) or better, else stay.
    if q.0 < here * 0.5 {
        q.1
    } else {
        0
    }
}

/// Smart placement for every range edge of several tracks' punches:
/// tracks with the same `key` (an edit group) get the same edges, placed
/// on their audio summed. `windows(track index, edge)` gives that
/// track's (old, new) windows around the edge (`window`). Edges keep a
/// crossfade (`2 h`) apart.
pub fn place_ranges(
    keys: &[i64],
    ranges: &mut [Vec<(i64, i64)>],
    h: i64,
    rate: u32,
    mut windows: impl FnMut(usize, i64) -> (Vec<f32>, Vec<f32>),
) {
    let mut ks: Vec<i64> = keys.to_vec();
    ks.sort();
    ks.dedup();
    for k in ks {
        let idx: Vec<usize> = (0..keys.len()).filter(|&i| keys[i] == k).collect();
        let Some(&first) = idx.first() else { continue };
        for ri in 0..ranges[first].len() {
            for edge in 0..2 {
                let at = if edge == 0 {
                    ranges[first][ri].0
                } else {
                    ranges[first][ri].1
                };
                let (mut old, mut new) = (Vec::new(), Vec::new());
                for &i in &idx {
                    let (o, n) = windows(i, at);
                    if old.is_empty() {
                        old = o;
                        new = n;
                    } else {
                        for (a, b) in old.iter_mut().zip(o) {
                            *a += b;
                        }
                        for (a, b) in new.iter_mut().zip(n) {
                            *a += b;
                        }
                    }
                }
                let off = place(&old, &new, rate, edge == 0, h.max(0) as usize);
                for &i in &idx {
                    if let Some(r) = ranges[i].get_mut(ri) {
                        if edge == 0 {
                            r.0 = (at + off).min(r.1 - 2 * h);
                        } else {
                            r.1 = (at + off).max(r.0 + 2 * h);
                        }
                    }
                }
            }
        }
    }
}

/// The samples of a window for `place`: half-length `half` either side of
/// `at`, from `read(timeline sample)`.
pub fn window(at: i64, half: usize, mut read: impl FnMut(i64) -> f32) -> Vec<f32> {
    (0..2 * half + 1)
        .map(|k| read(at - half as i64 + k as i64))
        .collect()
}

/// The half-length of `place`'s windows at `rate`.
pub fn window_half(rate: u32) -> usize {
    (((SMART_MS + CONTEXT_MS) / 1000.0) * rate as f64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tm() -> TempoMap {
        TempoMap::new(&Time::default(), 48000)
    }

    fn track_with(clips: Vec<Clip>) -> Track {
        let mut t = Track::new(1, "GTR", TrackKind::Audio);
        t.clips = clips.into_iter().map(std::sync::Arc::new).collect();
        t
    }

    fn aclip(id: u32, start_s: i64, frames: u64) -> Clip {
        Clip {
            id,
            start: tm().sample_to_beat(start_s as f64),
            name: "old".into(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames,
                takes: vec![AudioTake {
                    file: "media/old.wav".into(),
                    src: 0,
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
    fn a_punch_over_a_clip_is_a_take_comped_old_new_old() {
        let t = track_with(vec![aclip(5, 0, 480_000)]);
        let pass = Pass {
            fs: 96_000,
            n: 300_000,
        };
        let ops = punch_ops(
            &t,
            &tm(),
            "media/new.wav",
            &[pass],
            &[(192_000, 288_000)],
            20.0,
        );
        // Split where the file begins, the right half gets the take.
        assert_eq!(ops.len(), 2, "{ops:?}");
        let Op::SetClip { clip: l } = &ops[0] else {
            panic!()
        };
        assert_eq!(l.id, 5);
        let Op::AddClip { clip: r, .. } = &ops[1] else {
            panic!()
        };
        let ClipData::Audio { takes, frames, .. } = &r.data else {
            panic!()
        };
        assert_eq!(takes.len(), 2);
        assert_eq!(takes[0].src, 96_000, "the old take goes on");
        assert_eq!(takes[1].src, 0, "the new take lines up with the clip");
        assert_eq!(*frames, 480_000 - 96_000);
        assert_eq!(r.comp, vec![(0.0, 0), (96_000.0, 1), (192_000.0, 0)]);
        assert_eq!(r.x.v, 1);
    }

    #[test]
    fn a_punch_into_silence_is_a_clip_that_fades_in_and_out() {
        let t = track_with(Vec::new());
        let ops = punch_ops(
            &t,
            &tm(),
            "media/new.wav",
            &[Pass { fs: 0, n: 200_000 }],
            &[(48_000, 96_000)],
            20.0,
        );
        assert_eq!(ops.len(), 1);
        let Op::AddClip { clip, .. } = &ops[0] else {
            panic!()
        };
        let ClipData::Audio {
            frames,
            fade_in,
            fade_out,
            takes,
            ..
        } = &clip.data
        else {
            panic!()
        };
        assert_eq!(*fade_in, 960);
        assert_eq!(*fade_out, 960);
        assert_eq!(*frames, 48_000 + 960);
        assert_eq!(takes[0].src, 48_000 - 480);
    }

    #[test]
    fn a_punch_across_a_clip_edge_takes_the_clip_and_fills_the_gap() {
        let t = track_with(vec![aclip(5, 100_000, 100_000)]);
        let ops = punch_ops(
            &t,
            &tm(),
            "media/new.wav",
            &[Pass { fs: 0, n: 400_000 }],
            &[(50_000, 150_000)],
            20.0,
        );
        assert_eq!(ops.len(), 2, "{ops:?}");
        let Op::SetClip { clip: c } = &ops[0] else {
            panic!()
        };
        // The new take from the clip's start: no boundary there.
        assert_eq!(c.comp, vec![(0.0, 1), (50_000.0, 0)]);
        let Op::AddClip { clip: g, .. } = &ops[1] else {
            panic!()
        };
        let (gs, ge) = extent(g, &tm());
        assert_eq!(ge, 100_000, "the gap clip meets the clip");
        assert_eq!(gs, 50_000 - 480);
    }

    #[test]
    fn loop_passes_are_takes_and_the_newest_plays() {
        let t = track_with(vec![aclip(5, 0, 480_000)]);
        let passes = [
            Pass {
                fs: -10,
                n: 600_000,
            },
            Pass {
                fs: -200_010,
                n: 600_000,
            },
        ];
        let ops = punch_ops(
            &t,
            &tm(),
            "media/new.wav",
            &passes,
            &[(96_000, 144_000)],
            20.0,
        );
        let Op::SetClip { clip: c } = &ops[0] else {
            panic!("{ops:?}")
        };
        let ClipData::Audio { takes, .. } = &c.data else {
            panic!()
        };
        assert_eq!(takes.len(), 3);
        assert_eq!(takes[1].src, 10);
        assert_eq!(takes[2].src, 200_010);
        assert_eq!(c.comp[1], (96_000.0, 2));
    }

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((s >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.2
            })
            .collect()
    }

    /// Two microphones of one group: one cut for both, placed on their
    /// sum; a track of its own is placed on its own audio.
    #[test]
    fn a_group_gets_one_boundary() {
        let rate = 48000;
        let half = window_half(rate);
        let n = 2 * half + 1;
        // The close mic has the attack 30 ms after the edge, the far one
        // is quieter and later; the DI on its own has none.
        let attack = |at: usize, amp: f32| -> Vec<f32> {
            (0..n)
                .map(|k| {
                    if k >= at {
                        amp * ((k - at) as f32 * 0.07).sin()
                    } else {
                        0.0
                    }
                })
                .collect()
        };
        let keys = [7, 7, -3];
        let mut ranges = vec![vec![(100_000i64, 200_000i64)]; 3];
        place_ranges(&keys, &mut ranges, 480, rate, |i, at| {
            let new = match (i, at) {
                (0, 100_000) => attack(half + 1440, 0.5),
                (1, 100_000) => attack(half + 1500, 0.2),
                _ => vec![0.0; n],
            };
            (noise(n, 10 + i as u32), new)
        });
        assert_eq!(ranges[0], ranges[1], "one cut for the group");
        assert!(ranges[0][0].0 > 100_000, "{:?}", ranges[0]);
        assert_eq!(ranges[2][0].0, 100_000, "the DI stays");
    }

    #[test]
    fn smart_placement_finds_the_attack_and_the_quiet() {
        let rate = 48000;
        let half = window_half(rate);
        let n = 2 * half + 1;
        // A note starts 40 ms after the boundary in the new take.
        let mut new = vec![0.0f32; n];
        let at = half + 1920;
        for (k, v) in new.iter_mut().enumerate().skip(at) {
            *v = 0.5 * ((k - at) as f32 * 0.05).sin();
        }
        let old = noise(n, 3);
        let o = place(&old, &new, rate, true, 480);
        // Just before the attack: the crossfade (10 ms half) and 2 ms.
        let want = 1920 - 480 - 96;
        assert!((o - want as i64).abs() <= 300, "{o} vs {want}");
        // No attack: a gap of silence 50 ms early is the quiet place.
        let mut old = noise(n, 4);
        let mut new2 = noise(n, 5);
        let q = half - 2400;
        for k in q - 500..q + 500 {
            old[k] = 0.0;
            new2[k] = 0.0;
        }
        let o = place(&old, &new2, rate, false, 480);
        assert!((o + 2400).abs() <= 500, "{o}");
        // Even noise everywhere: it stays.
        let o = place(&noise(n, 6), &noise(n, 7), rate, true, 480);
        assert_eq!(o, 0);
    }
}

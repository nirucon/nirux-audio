//! Comping: the best sections of a clip's stacked takes, swiped into one
//! performance. A comp is a list of (offset from the clip start, take)
//! in `Clip::comp`, frames for audio clips and beats for MIDI clips; each
//! take plays from its offset to the next one. Audio comps are expanded
//! into one engine clip per section with short crossfades when the
//! program is compiled (`engine::program`), so the audio thread plays them
//! like any clip (no new code there). MIDI comps are written out as notes
//! (`comp_midi`).
use crate::model::*;

/// A comp: (offset, take) in time order.
pub type Comp = Vec<(f64, usize)>;

/// The crossfade at a comp boundary of a 1.2-1.4 comp (`ClipX::v` 0),
/// seconds.
pub const XFADE_S: f64 = 0.010;

/// A 1.4.1 comp boundary's crossfade unless it has its own (ms), equal
/// power: takes recorded one after the other are not correlated, so equal
/// power keeps the level through the boundary.
pub const XF_DEFAULT_MS: f32 = 20.0;
pub const XF_DEFAULT_CURVE: u8 = 1;
/// The crossfade lengths a boundary can have (ms).
pub const XF_MIN_MS: f32 = 5.0;
pub const XF_MAX_MS: f32 = 200.0;

fn is_audio(c: &Clip) -> bool {
    matches!(c.data, ClipData::Audio { .. })
}

/// The tolerance to find a boundary's crossfade by its offset.
fn tol(c: &Clip) -> f64 {
    if is_audio(c) {
        0.5
    } else {
        1e-6
    }
}

/// The comp's boundaries (offsets where a section begins, after 0).
pub fn boundaries(c: &Clip) -> Vec<f64> {
    c.comp.iter().skip(1).map(|s| s.0).collect()
}

/// The crossfade at the boundary at offset `at`: (ms, curve).
pub fn xf_of(c: &Clip, at: f64) -> (f32, u8) {
    let t = tol(c);
    if let Some(x) = c.x.xf.iter().find(|x| (x.at - at).abs() < t) {
        return (x.ms, x.curve);
    }
    if c.x.v >= 1 {
        (XF_DEFAULT_MS, XF_DEFAULT_CURVE)
    } else {
        let curve = match &c.data {
            ClipData::Audio { fade_curve, .. } => *fade_curve,
            _ => 0,
        };
        ((XFADE_S * 1000.0) as f32, curve)
    }
}

/// An audio clip's comp made a 1.4.1 comp (per-boundary crossfades): the
/// boundaries it has keep their 10 ms in the clip's fade shape, new ones
/// get the 1.4.1 default. Nothing for MIDI clips or 1.4.1 comps.
pub fn upgrade(c: &mut Clip) {
    if c.x.v >= 1 || !is_audio(c) {
        return;
    }
    for at in boundaries(c) {
        if !c.x.xf.iter().any(|x| (x.at - at).abs() < 0.5) {
            let (ms, curve) = xf_of(c, at);
            c.x.xf.push(Xf { at, ms, curve });
        }
    }
    c.x.v = 1;
    sort_xf(c);
}

fn sort_xf(c: &mut Clip) {
    c.x.xf.sort_by(|a, b| a.at.total_cmp(&b.at));
}

/// Boundary `at`'s crossfade set (length clamped to 5-200 ms).
pub fn set_xf(c: &mut Clip, at: f64, ms: f32, curve: u8) {
    upgrade(c);
    let t = tol(c);
    let ms = ms.clamp(XF_MIN_MS, XF_MAX_MS);
    let curve = curve.min(3);
    match c.x.xf.iter_mut().find(|x| (x.at - at).abs() < t) {
        Some(x) => {
            x.ms = ms;
            x.curve = curve;
        }
        None => c.x.xf.push(Xf { at, ms, curve }),
    }
    sort_xf(c);
}

/// Boundary `i` (index into `comp`, 1..) moved to offset `to`, kept at
/// least `gap` units from its neighbours; its crossfade moves along.
/// The offset it ended at.
pub fn move_boundary(c: &mut Clip, i: usize, to: f64, gap: f64) -> f64 {
    if i == 0 || i >= c.comp.len() {
        return to;
    }
    upgrade(c);
    let lo = c.comp[i - 1].0 + gap;
    let hi = c.comp.get(i + 1).map(|s| s.0).unwrap_or(units(c)) - gap;
    if hi < lo {
        return c.comp[i].0;
    }
    let to = to.clamp(lo, hi);
    let from = c.comp[i].0;
    let t = tol(c);
    let (ms, curve) = xf_of(c, from);
    c.x.xf.retain(|x| (x.at - from).abs() >= t);
    c.comp[i].0 = to;
    if (ms, curve) != (XF_DEFAULT_MS, XF_DEFAULT_CURVE) {
        c.x.xf.push(Xf { at: to, ms, curve });
        sort_xf(c);
    }
    to
}

/// Crossfades of boundaries that are gone are dropped.
fn prune_xf(c: &mut Clip) {
    if c.x.xf.is_empty() {
        return;
    }
    let t = tol(c);
    let b = boundaries(c);
    c.x.xf.retain(|x| b.iter().any(|a| (a - x.at).abs() < t));
}

/// The crossfades of a clip cut at `off`: (left, right moved to its own
/// start), like `split`.
pub fn split_xf(c: &Clip, off: f64) -> (Vec<Xf>, Vec<Xf>) {
    let l = c.x.xf.iter().filter(|x| x.at < off).copied().collect();
    let r =
        c.x.xf
            .iter()
            .filter(|x| x.at > off)
            .map(|x| Xf {
                at: x.at - off,
                ..*x
            })
            .collect();
    (l, r)
}

/// The clip's length in its comp units (frames or beats).
pub fn units(c: &Clip) -> f64 {
    match &c.data {
        ClipData::Midi { len, .. } => *len,
        ClipData::Audio { frames, .. } => *frames as f64,
    }
}

/// The take playing at offset `x` (the clip's own take without a comp).
pub fn take_at(c: &Clip, x: f64) -> usize {
    if c.comp.is_empty() {
        return c.take;
    }
    let i = c.comp.partition_point(|s| s.0 <= x);
    c.comp[i.saturating_sub(1)].1
}

/// The comp's sections: (from, to, take) covering `0..units`.
pub fn sections(c: &Clip) -> Vec<(f64, f64, usize)> {
    let len = units(c);
    if c.comp.is_empty() {
        return vec![(0.0, len, c.take)];
    }
    let mut v = Vec::with_capacity(c.comp.len());
    for (i, s) in c.comp.iter().enumerate() {
        let to = c.comp.get(i + 1).map(|n| n.0).unwrap_or(len).min(len);
        if to > s.0 {
            v.push((s.0, to, s.1));
        }
    }
    v
}

/// One section per change, the first at 0, takes that exist; a comp of
/// one take is no comp (that take plays).
pub fn tidy(c: &mut Clip) {
    let n = c.takes().max(1);
    let len = units(c);
    let mut out: Vec<(f64, usize)> = Vec::with_capacity(c.comp.len());
    let mut v = std::mem::take(&mut c.comp);
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (x, t) in v {
        let x = x.clamp(0.0, len);
        let t = t.min(n - 1);
        if x >= len && !out.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(l) if (l.0 - x).abs() < 1e-9 => l.1 = t,
            Some(l) if l.1 == t => {}
            _ => out.push((x, t)),
        }
    }
    if let Some(f) = out.first_mut() {
        f.0 = 0.0;
    }
    // Two in a row the same after the first moved to 0.
    out.dedup_by(|b, a| a.1 == b.1);
    if out.len() <= 1 {
        if let Some(f) = out.first() {
            c.take = f.1;
        }
        out.clear();
    }
    c.comp = out;
    prune_xf(c);
}

/// Take `take` plays from `a` to `b` (offsets; swiped on its lane).
pub fn swipe(c: &mut Clip, a: f64, b: f64, take: usize) {
    let len = units(c);
    let (a, b) = (a.min(b).clamp(0.0, len), a.max(b).clamp(0.0, len));
    if b - a <= 0.0 || take >= c.takes() {
        return;
    }
    // A new edit: the boundaries get their own crossfades (1.4.1).
    upgrade(c);
    if c.comp.is_empty() {
        c.comp = vec![(0.0, c.take)];
    }
    let after = take_at(c, b);
    c.comp.retain(|s| s.0 < a || s.0 > b);
    c.comp.push((a, take));
    if b < len {
        c.comp.push((b, after));
    }
    tidy(c);
    // The take the clip shows is the one most of the comp comes from.
    if !c.comp.is_empty() {
        c.take = take;
    }
}

/// The comp moved by `d` units (a left trim of `d`): sections before the
/// new start go, the take there starts it.
pub fn shift(c: &mut Clip, d: f64) {
    // An audio clip's gain envelope stays on the sound it was drawn on.
    if let ClipData::Audio { ext, .. } = &mut c.data {
        crate::model::shift_env(&mut ext.env, d.round() as i64);
    }
    // 1.11.0 proj: the comps that wait move with it.
    crate::comps::each_other(c, |o| shift_comp(o, d));
    shift_comp(c, d);
}

/// The comp of `c` moved by `d` units (`shift` without the envelope).
fn shift_comp(c: &mut Clip, d: f64) {
    if c.comp.is_empty() || d == 0.0 {
        return;
    }
    let first = take_at(c, d.max(0.0));
    for s in c.comp.iter_mut() {
        s.0 -= d;
    }
    for x in c.x.xf.iter_mut() {
        x.at -= d;
    }
    c.comp.retain(|s| s.0 > 0.0);
    c.comp.insert(0, (0.0, first));
    tidy(c);
}

/// A clip's comp cut at offset `off`: the left keeps what is before, the
/// right what is after (moved to its own start).
pub fn split(c: &Clip, off: f64) -> (Comp, Comp) {
    if c.comp.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let left: Vec<(f64, usize)> = c.comp.iter().filter(|s| s.0 < off).copied().collect();
    let mut right = vec![(0.0, take_at(c, off))];
    right.extend(
        c.comp
            .iter()
            .filter(|s| s.0 > off)
            .map(|s| (s.0 - off, s.1)),
    );
    (left, right)
}

/// A MIDI clip's comp written out: each section's notes (starting in it,
/// cut at its end) and controllers from its take. None without a comp.
pub fn comp_midi(c: &Clip) -> Option<MidiTake> {
    if c.comp.is_empty() {
        return None;
    }
    let ClipData::Midi { takes, .. } = &c.data else {
        return None;
    };
    let mut out = MidiTake::default();
    for (a, b, k) in sections(c) {
        let Some(t) = takes.get(k) else { continue };
        for n in t.notes.iter().filter(|n| n.0 >= a && n.0 < b) {
            out.notes.push(Note(n.0, n.1.min(b - n.0), n.2, n.3, n.4));
        }
        for l in &t.cc {
            let mut pts: Vec<(f64, f32)> = Vec::new();
            if let Some(v) = l.points.iter().rev().find(|p| p.0 <= a).map(|p| p.1) {
                pts.push((a, v));
            }
            pts.extend(l.points.iter().filter(|p| p.0 > a && p.0 < b).copied());
            if !pts.is_empty() {
                out.lane_like_mut(l).points.extend(pts);
            }
        }
    }
    out.sort();
    Some(out)
}

/// The engine sections of an audio comp: (offset of the first frame,
/// frames, take, fade in, fade out), each section reaching half the
/// crossfade into its neighbours. `xf` is the crossfade in frames.
pub fn audio_sections(c: &Clip, xf: u64) -> Vec<(u64, u64, usize, u64, u64)> {
    let ClipData::Audio {
        frames,
        fade_in,
        fade_out,
        ..
    } = &c.data
    else {
        return Vec::new();
    };
    let secs = sections(c);
    let last = secs.len().saturating_sub(1);
    let h = xf / 2;
    secs.iter()
        .enumerate()
        .map(|(i, &(a, b, k))| {
            let (a, b) = (a.round() as u64, (b.round() as u64).min(*frames));
            let s = if i == 0 { 0 } else { a.saturating_sub(h) };
            let e = if i == last {
                *frames
            } else {
                (b + h).min(*frames)
            };
            let fi = if i == 0 {
                *fade_in
            } else {
                a - s + h.min(*frames - a)
            };
            let fo = if i == last {
                *fade_out
            } else {
                e - b + h.min(b)
            };
            let len = e - s;
            (s, len, k, fi.min(len), fo.min(len))
        })
        .collect()
}

/// One engine section of a 1.4.1 audio comp (`audio_sections_v1`):
/// where it starts in the clip, its length, its take, the clip's own
/// fades (first and last section only) and the boundary crossfades in
/// and out with their shapes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sec {
    pub off: u64,
    pub len: u64,
    pub take: usize,
    pub fade_in: u64,
    pub fade_out: u64,
    pub xin: u64,
    pub cin: u8,
    pub xout: u64,
    pub cout: u8,
}

/// The crossfades of a 1.4.1 comp's boundaries in frames at `rate`:
/// (start of the crossfade, length, curve) per boundary. Each is centred
/// on its boundary and no longer than the sections on either side, so
/// two never overlap.
pub fn xf_frames(c: &Clip, rate: f64) -> Vec<(u64, u64, u8)> {
    let ClipData::Audio { frames, .. } = &c.data else {
        return Vec::new();
    };
    let secs = sections(c);
    let mut out = Vec::with_capacity(secs.len().saturating_sub(1));
    for i in 1..secs.len() {
        let a = (secs[i].0.round() as u64).min(*frames);
        let (ms, curve) = xf_of(c, secs[i].0);
        let room_l = a - (secs[i - 1].0.round() as u64).min(a);
        let room_r = (secs[i].1.round() as u64).min(*frames).saturating_sub(a);
        // Half of each neighbour at most, so the next boundary's fade
        // still fits.
        let want = ((ms as f64 / 1000.0) * rate).round() as u64;
        let len = want.min(room_l).min(room_r).max(2);
        let h = len / 2;
        let s = a.saturating_sub(h);
        let len = len.min(*frames - s);
        out.push((s, len, curve));
    }
    out
}

/// The engine sections of a 1.4.1 audio comp (`ClipX::v` 1): each
/// section runs from its boundary's crossfade start to the end of the
/// next boundary's crossfade, fading in and out over them.
pub fn audio_sections_v1(c: &Clip, rate: f64) -> Vec<Sec> {
    let ClipData::Audio {
        frames,
        fade_in,
        fade_out,
        ..
    } = &c.data
    else {
        return Vec::new();
    };
    let secs = sections(c);
    let xf = xf_frames(c, rate);
    let last = secs.len().saturating_sub(1);
    let mut out = Vec::with_capacity(secs.len());
    for (i, &(_, _, k)) in secs.iter().enumerate() {
        let (s, xin, cin) = if i == 0 {
            (0, 0, 0)
        } else {
            let (s, l, cv) = xf[i - 1];
            (s, l, cv)
        };
        let (e, xout, cout) = if i == last {
            (*frames, 0, 0)
        } else {
            let (s2, l, cv) = xf[i];
            (s2 + l, l, cv)
        };
        if e <= s {
            continue;
        }
        let len = e - s;
        out.push(Sec {
            off: s,
            len,
            take: k,
            fade_in: if i == 0 { (*fade_in).min(len) } else { 0 },
            fade_out: if i == last { (*fade_out).min(len) } else { 0 },
            xin: xin.min(len),
            cin,
            xout: xout.min(len),
            cout,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(takes: usize, frames: u64) -> Clip {
        Clip {
            id: 1,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: takes - 1,
            data: ClipData::Audio {
                frames,
                takes: (0..takes)
                    .map(|k| AudioTake {
                        file: format!("media/t{k}.wav"),
                        src: 0,
                    })
                    .collect(),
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
    fn a_swipe_puts_a_take_in_a_section() {
        let mut c = audio(3, 1000);
        swipe(&mut c, 200.0, 500.0, 0);
        assert_eq!(c.comp, vec![(0.0, 2), (200.0, 0), (500.0, 2)]);
        swipe(&mut c, 400.0, 800.0, 1);
        assert_eq!(c.comp, vec![(0.0, 2), (200.0, 0), (400.0, 1), (800.0, 2)]);
        // Over everything: no comp, that take plays.
        swipe(&mut c, 0.0, 1000.0, 1);
        assert!(c.comp.is_empty());
        assert_eq!(c.take, 1);
    }

    #[test]
    fn swipes_join_the_same_take() {
        let mut c = audio(2, 1000);
        swipe(&mut c, 0.0, 300.0, 0);
        swipe(&mut c, 300.0, 600.0, 0);
        assert_eq!(c.comp, vec![(0.0, 0), (600.0, 1)]);
        assert_eq!(take_at(&c, 599.0), 0);
        assert_eq!(take_at(&c, 600.0), 1);
    }

    #[test]
    fn sections_cross_fade_into_each_other() {
        let mut c = audio(2, 1000);
        swipe(&mut c, 400.0, 1000.0, 0);
        let s = audio_sections(&c, 20);
        assert_eq!(s.len(), 2);
        // Take 1 from 0 to 410 fading out over 20; take 0 from 390.
        assert_eq!(s[0], (0, 410, 1, 0, 20));
        assert_eq!(s[1], (390, 610, 0, 20, 0));
        // The two fades sum to one across the boundary.
        for f in 390..410u64 {
            let out = (410 - f) as f32 / 20.0;
            let inn = (f - 390) as f32 / 20.0;
            assert!((out + inn - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn a_trim_and_a_split_keep_the_comp_in_place() {
        let mut c = audio(3, 1000);
        swipe(&mut c, 200.0, 500.0, 0);
        let (l, r) = split(&c, 300.0);
        assert_eq!(l, vec![(0.0, 2), (200.0, 0)]);
        assert_eq!(r, vec![(0.0, 0), (200.0, 2)]);
        shift(&mut c, 250.0);
        assert_eq!(c.comp, vec![(0.0, 0), (250.0, 2)]);
    }

    #[test]
    fn a_midi_comp_takes_notes_from_each_section() {
        let take = |k: u8| MidiTake {
            notes: (0..4)
                .map(|i| Note(i as f64, 1.5, 60 + k, 100, 0))
                .collect(),
            cc: vec![CcLane {
                cc: 1,
                key: None,
                points: vec![(0.0, k as f32 / 10.0)],
            }],
        };
        let mut c = Clip {
            id: 1,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                len: 4.0,
                takes: vec![take(0), take(1)],
                looped: None,
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        };
        swipe(&mut c, 2.0, 4.0, 1);
        let m = comp_midi(&c).unwrap();
        let keys: Vec<u8> = m.notes.iter().map(|n| n.2).collect();
        assert_eq!(keys, vec![60, 60, 61, 61]);
        // The note at 1 is cut where the next section starts.
        assert_eq!(m.notes[1].1, 1.0);
        assert_eq!(m.cc[0].points, vec![(0.0, 0.0), (2.0, 0.1)]);
        assert_eq!(c.played_midi().unwrap().notes.len(), 4);
    }
}

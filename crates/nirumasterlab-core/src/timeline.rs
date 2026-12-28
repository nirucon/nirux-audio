//! The album timeline: tracks made of clips, laid out one after another
//! with gaps or crossfades, CD markers apart from the clip edges, the
//! edit operations of the Timeline page (move, reorder, trim, fades,
//! split, gain, markers) with snapping, and the undo history.
//!
//! The timeline is a sequence, never free placement: a track starts a
//! gap after the previous one ends (or overlaps it in a crossfade), and
//! inside a track every clip starts `pre` seconds after the clip before
//! it ends (an overlap when `pre` is negative). Moving a clip therefore
//! moves everything after it (a ripple edit), and clips can never pile
//! up three deep.
//!
//! Non-destructive: a clip names a file and a range of it; gain, repair
//! and fades are applied when the track is composed for playback or a
//! render. Source files are only ever read.
//!
//! Fades: a track's outer fades (the first clip's fade in, the last
//! clip's fade out) are applied after the master, as in 0.12, so the
//! limiter never works against them. Joins between the clips of a track
//! (their fades and crossfades) shape the mix going into the chain.
use crate::audio::{Audio, Job};
use crate::project::{Clip, Curve, Project, Repair, Track, TrackMarker};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// CD frames (sectors) per second.
pub const CD_FPS: f64 = 75.0;

// ---------------------------------------------------------------- reading and composing

/// Decoded files, by path, for one composition.
#[derive(Default)]
pub struct Sources {
    files: HashMap<PathBuf, (Vec<f32>, Vec<f32>, u32)>,
}

impl Sources {
    fn get(&mut self, path: &Path) -> Result<&(Vec<f32>, Vec<f32>, u32), String> {
        if !self.files.contains_key(path) {
            let d =
                crate::decode::decode_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let rate = d.rate;
            let mut ch = d.channels;
            if ch.len() == 1 {
                let c = ch[0].clone();
                ch.push(c);
            }
            let r = ch.pop().unwrap_or_default();
            let l = ch.pop().unwrap_or_default();
            self.files.insert(path.to_path_buf(), (l, r, rate));
        }
        Ok(&self.files[path])
    }
}

/// Frames [a, b) for edit points `start` and `end` (0: to the end) in a
/// file of `n` frames.
pub fn edit_range(n: usize, rate: u32, start: f64, end: f64) -> (usize, usize) {
    let a = ((start * rate as f64) as usize).min(n);
    let b = if end > 0.0 {
        ((end * rate as f64) as usize).clamp(a, n)
    } else {
        n
    };
    (a, b)
}

/// The quietest stretch of `len` frames (hop len/2) with any signal,
/// for learning noise automatically.
fn quietest(l: &[f32], r: &[f32], len: usize) -> Option<(usize, usize)> {
    if l.len() < len || len == 0 {
        return None;
    }
    let hop = (len / 2).max(1);
    let mut best: Option<(f64, usize)> = None;
    let mut i = 0;
    while i + len <= l.len() {
        let e: f64 = l[i..i + len]
            .iter()
            .zip(&r[i..i + len])
            .map(|(a, b)| (*a as f64).powi(2) + (*b as f64).powi(2))
            .sum();
        // Digital silence teaches nothing about the noise.
        if e > 1e-12 && best.is_none_or(|(b, _)| e < b) {
            best = Some((e, i));
        }
        i += hop;
    }
    best.map(|(_, i)| (i, i + len))
}

/// The repair in its order (restore, then NIRUSAMPLE's clicks, hum and
/// noise) on a clip.
/// `full` is the whole file (for a noise region outside the clip).
pub fn repair_clip(
    l: &[f32],
    r: &[f32],
    rate: u32,
    rep: &Repair,
    full: Option<(&[f32], &[f32])>,
) -> (Vec<f32>, Vec<f32>) {
    let job = Job::new();
    let mut x = Audio::new(rate as f32, vec![l.to_vec(), r.to_vec()]);
    if rep.restore > 0.0 {
        // First, so the flat tops are round again before anything else
        // looks at them (0.15).
        if let [a, b] = &mut x.ch[..] {
            crate::restore::restore(a, b, rate, rep.restore);
        }
    }
    if rep.declick > 0.0 {
        x = crate::repair::declick(&x, rep.declick, &job).0;
    }
    if rep.dehum != 0.0 {
        let f = if rep.dehum < 0.0 {
            crate::repair::detect_hum(&x)
        } else {
            Some(rep.dehum)
        };
        if let Some(f) = f {
            x = crate::repair::dehum(&x, f, rep.hum_harmonics.max(1) as usize, 30.0, &job);
        }
    }
    if rep.denoise > 0.0 {
        let region: Option<Audio> = match full {
            Some((fl, fr)) if rep.noise_to > rep.noise_from => {
                let (a, b) = edit_range(fl.len(), rate, rep.noise_from, rep.noise_to);
                Some(Audio::new(
                    rate as f32,
                    vec![fl[a..b].to_vec(), fr[a..b].to_vec()],
                ))
            }
            _ => {
                let len = (rate as usize) / 2;
                quietest(&x.ch[0], &x.ch[1], len).map(|(a, b)| {
                    Audio::new(
                        rate as f32,
                        vec![x.ch[0][a..b].to_vec(), x.ch[1][a..b].to_vec()],
                    )
                })
            }
        };
        if let Some(p) = region.as_ref().and_then(crate::repair::learn_noise) {
            x = crate::repair::denoise(&x, &p, rep.denoise, rep.denoise_sens, &job);
        }
    }
    let mut ch = x.ch;
    let rr = ch.pop().unwrap_or_default();
    let ll = ch.pop().unwrap_or_default();
    (ll, rr)
}

/// One clip's audio: the range, repaired, with its gain, at `rate`.
pub fn read_clip(
    src: &mut Sources,
    p: &Project,
    c: &Clip,
    rate: Option<u32>,
) -> Result<(Vec<f32>, Vec<f32>, u32), String> {
    let path = p.resolve(&c.file);
    let (fl, fr, frate) = src.get(&path)?;
    let frate = *frate;
    let (a, b) = edit_range(fl.len(), frate, c.start, c.end);
    let (mut l, mut r) = if c.repair.active() {
        repair_clip(&fl[a..b], &fr[a..b], frate, &c.repair, Some((fl, fr)))
    } else {
        (fl[a..b].to_vec(), fr[a..b].to_vec())
    };
    if c.gain != 0.0 {
        let g = niruaudio::dsp::db_to_gain(c.gain);
        for v in l.iter_mut().chain(r.iter_mut()) {
            *v *= g;
        }
    }
    let out = rate.unwrap_or(frate);
    if out != frate {
        let (x, y) = crate::src::convert_stereo(&l, &r, frate, out);
        l = x;
        r = y;
    }
    Ok((l, r, out))
}

/// Join `next` onto `out` with a clip's join settings.
pub fn join(out: &mut (Vec<f32>, Vec<f32>), next: (Vec<f32>, Vec<f32>), rate: u32, c: &Clip) {
    let (mut nl, mut nr) = next;
    let n = out.0.len();
    if c.pre < 0.0 {
        let ov = ((-c.pre * rate as f64) as usize).min(n).min(nl.len());
        for i in 0..ov {
            let t = (i as f32 + 0.5) / ov as f32;
            let fi = c.curve.gain(t);
            let fo = c.curve.gain(1.0 - t);
            let k = n - ov + i;
            out.0[k] = out.0[k] * fo + nl[i] * fi;
            out.1[k] = out.1[k] * fo + nr[i] * fi;
        }
        out.0.extend_from_slice(&nl[ov..]);
        out.1.extend_from_slice(&nr[ov..]);
        return;
    }
    let f = (c.fade * rate as f64) as usize;
    let fo = f.min(n);
    for k in 0..fo {
        let t = ((fo - k) as f32 - 0.5) / fo as f32;
        let g = c.curve.gain(t);
        out.0[n - fo + k] *= g;
        out.1[n - fo + k] *= g;
    }
    let fi = f.min(nl.len());
    for i in 0..fi {
        let g = c.curve.gain((i as f32 + 0.5) / fi as f32);
        nl[i] *= g;
        nr[i] *= g;
    }
    let gap = (c.pre * rate as f64).round() as usize;
    out.0.resize(n + gap, 0.0);
    out.1.resize(n + gap, 0.0);
    out.0.extend_from_slice(&nl);
    out.1.extend_from_slice(&nr);
}

/// Track `i` as it goes into the chain: its clips read, repaired, with
/// their gains, joined, at the first clip's rate, its inserts and its
/// problem spot fixes (0.60). A track of one clip with no gain, no
/// repair and no fixes is exactly the range of its file.
pub fn compose_track(p: &Project, i: usize) -> Result<(Vec<f32>, Vec<f32>, u32), String> {
    let mut src = Sources::default();
    compose_with(&mut src, p, &p.tracks[i])
}

pub fn compose_with(
    src: &mut Sources,
    p: &Project,
    t: &Track,
) -> Result<(Vec<f32>, Vec<f32>, u32), String> {
    let clips = t.all_clips();
    let (l, r, rate) = read_clip(src, p, &clips[0], None)?;
    let mut out = (l, r);
    for c in &clips[1..] {
        let (l, r, _) = read_clip(src, p, c, Some(rate))?;
        join(&mut out, (l, r), rate, c);
    }
    // The track's plugin inserts, before its chain.
    if t.inserts.iter().any(|i| !i.bypass) {
        let list: Vec<&crate::project::Insert> = t.inserts.iter().collect();
        out = crate::inserts::process(p, &list, out.0, out.1, rate)?;
    }
    // 0.60: the problem spot fixes, each only in its range.
    crate::spots::apply(&mut out.0, &mut out.1, rate, &t.spot_fixes);
    Ok((out.0, out.1, rate))
}

/// A track's outer fades (after the master) with their curves.
pub fn outer_fades(l: &mut [f32], r: &mut [f32], rate: u32, t: &Track) {
    let n = l.len();
    let fi = ((t.fade_in * rate as f64) as usize).min(n);
    for i in 0..fi {
        let g = t.curve_in.gain((i as f32 + 0.5) / fi as f32);
        l[i] *= g;
        r[i] *= g;
    }
    let fo = ((t.fade_out * rate as f64) as usize).min(n);
    for k in 0..fo {
        let i = n - fo + k;
        let g = t.curve_out.gain(((fo - k) as f32 - 0.5) / fo as f32);
        l[i] *= g;
        r[i] *= g;
    }
}

// ---------------------------------------------------------------- layout

/// Clip lengths (seconds, after the edit points) and file lengths, per
/// track and clip, as the app knows them from probing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lengths {
    pub clip: Vec<Vec<f64>>,
    pub file: Vec<Vec<f64>>,
}

impl Lengths {
    /// From file lengths (seconds; 0 when unknown).
    pub fn from_files(p: &Project, file: Vec<Vec<f64>>) -> Lengths {
        let clip = p
            .tracks
            .iter()
            .zip(&file)
            .map(|(t, fs)| {
                t.all_clips()
                    .iter()
                    .zip(fs)
                    .map(|(c, f)| {
                        let end = if c.end > 0.0 { c.end.min(*f) } else { *f };
                        (end - c.start).max(0.0)
                    })
                    .collect()
            })
            .collect();
        Lengths { clip, file }
    }

    fn get(&self, t: usize, c: usize) -> f64 {
        self.clip
            .get(t)
            .and_then(|v| v.get(c))
            .copied()
            .unwrap_or(0.0)
    }
}

/// Probe every clip's file: the lengths and each track's first rate.
pub fn probe_lengths(p: &Project) -> Result<(Lengths, Vec<u32>), String> {
    let mut files = Vec::new();
    let mut rates = Vec::new();
    for t in &p.tracks {
        let mut v = Vec::new();
        for (k, c) in t.all_clips().iter().enumerate() {
            let path = p.resolve(&c.file);
            let pr = crate::decode::probe(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if k == 0 {
                rates.push(pr.rate);
            }
            v.push(pr.frames as f64 / pr.rate.max(1) as f64);
        }
        files.push(v);
    }
    Ok((Lengths::from_files(p, files), rates))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placed {
    pub track: usize,
    pub clip: usize,
    /// Where it starts on the timeline and how long it is (seconds).
    pub start: f64,
    pub len: f64,
}

impl Placed {
    pub fn end(&self) -> f64 {
        self.start + self.len
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Span {
    /// Where the gap before the track starts (CD index 0, the end of the
    /// previous track), its first clip's start, its last clip's end and
    /// its CD start (index 1: start plus the marker).
    pub pregap: f64,
    pub start: f64,
    pub end: f64,
    pub index1: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub clips: Vec<Placed>,
    pub tracks: Vec<Span>,
    pub total: f64,
}

impl Layout {
    /// The clip under time `x` (the later one in an overlap).
    pub fn clip_at(&self, x: f64) -> Option<usize> {
        self.clips.iter().rposition(|c| x >= c.start && x < c.end())
    }

    /// Every clip edge, track start and CD marker (for snapping).
    pub fn edges(&self) -> Vec<f64> {
        let mut v: Vec<f64> = Vec::new();
        for c in &self.clips {
            v.push(c.start);
            v.push(c.end());
        }
        for t in &self.tracks {
            v.push(t.index1);
        }
        v
    }

    pub fn index_of(&self, track: usize, clip: usize) -> Option<usize> {
        self.clips
            .iter()
            .position(|c| c.track == track && c.clip == clip)
    }
}

/// Where everything sits, as the render places it (digital: the first
/// track starts after its own gap; a CD adds the 2 s first pregap).
pub fn layout(p: &Project, lens: &Lengths) -> Layout {
    let mut out = Layout::default();
    let mut prev_end = 0.0f64;
    let mut prev_len = 0.0f64;
    for (ti, t) in p.tracks.iter().enumerate() {
        let clips = t.all_clips();
        // The track's own length: its clips joined.
        let mut rel: Vec<(f64, f64)> = Vec::new();
        let mut end = 0.0f64;
        for (ci, c) in clips.iter().enumerate() {
            let len = lens.get(ti, ci);
            let start = if ci == 0 {
                0.0
            } else if c.pre < 0.0 {
                let prev = rel.last().map(|x| x.1).unwrap_or(0.0);
                end - (-c.pre).min(prev).min(len)
            } else {
                end + c.pre
            };
            rel.push((start, len));
            end = start + len;
        }
        let tlen = end;
        let (start, pregap) = if ti == 0 {
            (t.gap, 0.0)
        } else if t.crossfade > 0.0 {
            let x = t.crossfade.min(prev_len).min(tlen);
            (prev_end - x, prev_end - x)
        } else {
            (prev_end + t.gap, prev_end)
        };
        for (ci, (s, len)) in rel.iter().enumerate() {
            out.clips.push(Placed {
                track: ti,
                clip: ci,
                start: start + s,
                len: *len,
            });
        }
        out.tracks.push(Span {
            pregap,
            start,
            end: start + tlen,
            index1: (start + t.marker).clamp(pregap, start + tlen),
        });
        prev_end = start + tlen;
        prev_len = tlen;
    }
    out.total = prev_end;
    out
}

// ---------------------------------------------------------------- snapping

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    /// Grid in seconds (None: off).
    pub grid: Option<f64>,
    pub cd_frames: bool,
    pub edges: bool,
}

impl Default for Snap {
    fn default() -> Self {
        Snap {
            grid: None,
            cd_frames: true,
            edges: true,
        }
    }
}

/// Snap `x` (seconds): to an edge within `tolerance`, else to the grid,
/// then to a whole CD frame.
pub fn snap(x: f64, s: &Snap, edges: &[f64], tolerance: f64) -> f64 {
    if s.edges {
        if let Some(e) = edges
            .iter()
            .copied()
            .filter(|e| (e - x).abs() <= tolerance)
            .min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
        {
            return e;
        }
    }
    let mut v = x;
    if let Some(g) = s.grid.filter(|g| *g > 0.0) {
        v = (v / g).round() * g;
    }
    if s.cd_frames {
        v = (v * CD_FPS).round() / CD_FPS;
    }
    v
}

// ---------------------------------------------------------------- edits

/// The offset of a clip from the end of what comes before it: the
/// track's gap (or minus its crossfade) for a first clip, else `pre`.
pub fn offset(p: &Project, track: usize, clip: usize) -> f64 {
    let t = &p.tracks[track];
    if clip == 0 {
        if t.crossfade > 0.0 && track > 0 {
            -t.crossfade
        } else {
            t.gap
        }
    } else {
        t.clips[clip - 1].pre
    }
}

/// Set that offset (an overlap is limited to the shorter neighbour).
pub fn set_offset(p: &mut Project, lens: &Lengths, track: usize, clip: usize, v: f64) {
    let lay = layout(p, lens);
    let me = lay.index_of(track, clip).map(|k| lay.clips[k]);
    let before = lay
        .index_of(track, clip)
        .and_then(|k| k.checked_sub(1))
        .map(|k| lay.clips[k].len)
        .unwrap_or(0.0);
    let len = me.map(|m| m.len).unwrap_or(0.0);
    let t = &mut p.tracks[track];
    if clip == 0 {
        if v >= 0.0 || track == 0 {
            t.gap = v.max(0.0);
            t.crossfade = 0.0;
        } else {
            // The previous track's whole length is the most it can overlap.
            let prev = lay
                .tracks
                .get(track.wrapping_sub(1))
                .map(|s| s.end - s.start)
                .unwrap_or(0.0);
            t.crossfade = (-v).min(prev).min(len);
            t.gap = 0.0;
        }
    } else {
        let max = before.min(len);
        t.clips[clip - 1].pre = v.max(-max);
    }
}

/// Move a clip (and, as a ripple, everything after it) by `delta` s.
pub fn move_clip(p: &mut Project, lens: &Lengths, track: usize, clip: usize, delta: f64) {
    let v = offset(p, track, clip) + delta;
    set_offset(p, lens, track, clip, v);
}

/// Move track `from` to position `to` (with all its clips).
pub fn reorder_track(p: &mut Project, from: usize, to: usize) -> bool {
    let n = p.tracks.len();
    if from >= n || to >= n || from == to {
        return false;
    }
    let t = p.tracks.remove(from);
    p.tracks.insert(to, t);
    // The first track's gap means silence at the start: keep 0 there.
    true
}

/// Swap two neighbouring clips of a track (an inner reorder).
pub fn swap_clips(p: &mut Project, track: usize, a: usize) -> bool {
    let t = &mut p.tracks[track];
    let mut all = t.all_clips();
    if a + 1 >= all.len() {
        return false;
    }
    // The joins stay where they were; the audio changes places.
    let (j0, j1) = (all[a].clone(), all[a + 1].clone());
    let (pa, fa, ca) = (j0.pre, j0.fade, j0.curve);
    let (pb, fb, cb) = (j1.pre, j1.fade, j1.curve);
    all[a] = Clip {
        pre: pa,
        fade: fa,
        curve: ca,
        ..j1
    };
    all[a + 1] = Clip {
        pre: pb,
        fade: fb,
        curve: cb,
        ..j0
    };
    t.set_all_clips(all);
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
}

/// Trim a clip's edge by `delta` seconds of its file. Trimming the start
/// keeps the audio where it is on the timeline (the gap before grows);
/// trimming the end moves what comes after.
pub fn trim(p: &mut Project, lens: &Lengths, track: usize, clip: usize, edge: Edge, delta: f64) {
    let full = lens
        .file
        .get(track)
        .and_then(|v| v.get(clip))
        .copied()
        .unwrap_or(f64::MAX);
    let mut all = p.tracks[track].all_clips();
    let c = &mut all[clip];
    let end_now = if c.end > 0.0 { c.end.min(full) } else { full };
    match edge {
        Edge::Start => {
            let s = (c.start + delta).clamp(0.0, (end_now - 0.01).max(0.0));
            let d = s - c.start;
            c.start = s;
            p.tracks[track].set_all_clips(all);
            if d != 0.0 {
                let v = offset(p, track, clip) + d;
                let mut l2 = lens.clone();
                if let Some(x) = l2.clip.get_mut(track).and_then(|v| v.get_mut(clip)) {
                    *x -= d;
                }
                set_offset(p, &l2, track, clip, v);
                if clip == 0 {
                    // The track now starts later: its markers stay on
                    // the audio.
                    let t = &mut p.tracks[track];
                    for m in &mut t.markers {
                        m.at -= d;
                    }
                    t.tidy_markers(0.0);
                }
            }
        }
        Edge::End => {
            let e = (end_now + delta).clamp(c.start + 0.01, full);
            c.end = if (full - e).abs() < 1e-9 { 0.0 } else { e };
            p.tracks[track].set_all_clips(all);
        }
    }
}

/// Split the clip under timeline time `x` into two clips (a seamless
/// butt join); returns the new clip's (track, clip).
pub fn split(p: &mut Project, lens: &Lengths, x: f64) -> Option<(usize, usize)> {
    let lay = layout(p, lens);
    let k = lay.clip_at(x)?;
    let pl = lay.clips[k];
    let at = x - pl.start;
    if at < 0.01 || pl.len - at < 0.01 {
        return None;
    }
    let t = &mut p.tracks[pl.track];
    let mut all = t.all_clips();
    let c = all[pl.clip].clone();
    let cut = c.start + at;
    all[pl.clip].end = cut;
    let second = Clip {
        start: cut,
        pre: 0.0,
        fade: 0.0,
        curve: Curve::Smooth,
        ..c
    };
    all.insert(pl.clip + 1, second);
    t.set_all_clips(all);
    Some((pl.track, pl.clip + 1))
}

/// Join a clip back onto the one before it when it continues the same
/// file seamlessly (undoing a split); else remove nothing.
pub fn remove_clip(p: &mut Project, track: usize, clip: usize) -> bool {
    let t = &mut p.tracks[track];
    let mut all = t.all_clips();
    if clip == 0 || clip >= all.len() {
        return false;
    }
    all.remove(clip);
    t.set_all_clips(all);
    true
}

pub fn set_gain(p: &mut Project, track: usize, clip: usize, db: f32) {
    let mut all = p.tracks[track].all_clips();
    if let Some(c) = all.get_mut(clip) {
        c.gain = db.clamp(-48.0, 24.0);
    }
    p.tracks[track].set_all_clips(all);
}

/// A track's outer fade (`out`: the fade out) length and shape.
pub fn set_outer_fade(
    p: &mut Project,
    lens: &Lengths,
    track: usize,
    out: bool,
    secs: f64,
    curve: Curve,
) {
    let lay = layout(p, lens);
    let len = lay
        .tracks
        .get(track)
        .map(|s| s.end - s.start)
        .unwrap_or(0.0);
    let t = &mut p.tracks[track];
    let v = secs.clamp(0.0, len.max(0.0));
    if out {
        t.fade_out = v;
        t.curve_out = curve;
    } else {
        t.fade_in = v;
        t.curve_in = curve;
    }
}

/// A join's fade (clip > 0).
pub fn set_join(p: &mut Project, track: usize, clip: usize, fade: f64, curve: Curve) {
    if clip == 0 {
        return;
    }
    if let Some(c) = p.tracks[track].clips.get_mut(clip - 1) {
        c.fade = fade.clamp(0.0, 60.0);
        c.curve = curve;
    }
}

/// Put a track's CD start (index 1) at timeline time `x`.
pub fn set_marker(p: &mut Project, lens: &Lengths, track: usize, x: f64) {
    let lay = layout(p, lens);
    let Some(s) = lay.tracks.get(track) else {
        return;
    };
    let v = x.clamp(s.pregap, s.end) - s.start;
    p.tracks[track].marker = (v * CD_FPS).round() / CD_FPS;
}

/// Add an index mark at timeline time `x` (in the track it falls in,
/// after its index 1); returns the track.
pub fn add_index(p: &mut Project, lens: &Lengths, x: f64) -> Option<usize> {
    let lay = layout(p, lens);
    let ti = lay.tracks.iter().rposition(|s| x > s.index1 && x < s.end)?;
    let v = ((x - lay.tracks[ti].index1) * CD_FPS).round() / CD_FPS;
    let t = &mut p.tracks[ti];
    if !t.indexes.iter().any(|i| (i - v).abs() < 1.0 / CD_FPS) {
        t.indexes.push(v);
        t.indexes.sort_by(|a, b| a.total_cmp(b));
    }
    Some(ti)
}

/// Clips of each side as the timeline shows them: (side name, first
/// track, last track, seconds).
pub fn sides(p: &Project, lay: &Layout, max: f64) -> Vec<(String, usize, usize, f64)> {
    let lens: Vec<f64> = lay.tracks.iter().map(|s| s.end - s.start).collect();
    let explicit: Vec<String> = p.tracks.iter().map(|t| t.side.clone()).collect();
    let names = crate::deliver::split_sides(&lens, &explicit, 2, max);
    let mut out: Vec<(String, usize, usize, f64)> = Vec::new();
    for (i, n) in names.iter().enumerate() {
        match out.last_mut() {
            Some(last) if &last.0 == n => {
                last.2 = i;
                last.3 = lay.tracks[i].end - lay.tracks[last.1].start;
            }
            _ => out.push((n.clone(), i, i, lens[i])),
        }
    }
    out
}

// ---------------------------------------------------------------- track markers

/// A track marker at timeline time `x` in the track it falls in (after
/// its start, 0.60); returns (track, marker index). Below 0.5 s from the
/// track's start or end, or on another marker, nothing is added.
pub fn add_track_marker(p: &mut Project, lens: &Lengths, x: f64) -> Option<(usize, usize)> {
    let lay = layout(p, lens);
    let ti = lay.tracks.iter().rposition(|s| x > s.start && x < s.end)?;
    let s = lay.tracks[ti];
    let at = x - s.start;
    let t = &mut p.tracks[ti];
    if at < 0.5 || s.end - x < 0.5 || t.markers.iter().any(|m| (m.at - at).abs() < 0.5) {
        return None;
    }
    t.markers.push(TrackMarker {
        at,
        ..Default::default()
    });
    t.tidy_markers(s.end - s.start);
    let k = t.markers.iter().position(|m| m.at == at)?;
    Some((ti, k))
}

/// Move marker `k` of `track` to timeline time `x` (kept inside the
/// track and between its neighbours).
pub fn move_track_marker(p: &mut Project, lens: &Lengths, track: usize, k: usize, x: f64) {
    let lay = layout(p, lens);
    let Some(s) = lay.tracks.get(track).copied() else {
        return;
    };
    let Some(t) = p.tracks.get_mut(track) else {
        return;
    };
    let lo = if k == 0 {
        0.5
    } else {
        t.markers[k - 1].at + 0.5
    };
    let hi = t
        .markers
        .get(k + 1)
        .map(|m| m.at - 0.5)
        .unwrap_or(s.end - s.start - 0.5);
    if let Some(m) = t.markers.get_mut(k) {
        if hi >= lo {
            m.at = (x - s.start).clamp(lo, hi);
        }
    }
}

/// One album track (song) on the timeline (0.60).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SongSpan {
    pub track: usize,
    /// The song of the track (0: before its first marker).
    pub song: usize,
    /// Where it starts and ends (seconds on the timeline).
    pub start: f64,
    pub end: f64,
}

/// Every song on the timeline in album order (0.60).
pub fn song_spans(p: &Project, lay: &Layout) -> Vec<SongSpan> {
    let mut v = Vec::new();
    for (i, (t, s)) in p.tracks.iter().zip(&lay.tracks).enumerate() {
        let mut starts = vec![s.start];
        starts.extend(t.markers.iter().map(|m| s.start + m.at));
        for k in 0..starts.len() {
            v.push(SongSpan {
                track: i,
                song: k,
                start: starts[k],
                end: starts.get(k + 1).copied().unwrap_or(s.end),
            });
        }
    }
    v
}

/// The seconds to hear across the join after song `song` of `track`
/// (0.60): its last `secs` seconds and the next song's first, with the
/// gap between them; None for the album's last song.
pub fn join_range(
    p: &Project,
    lay: &Layout,
    track: usize,
    song: usize,
    secs: f64,
) -> Option<(f64, f64)> {
    let v = song_spans(p, lay);
    let k = v.iter().position(|s| s.track == track && s.song == song)?;
    let (a, b) = (v[k], *v.get(k + 1)?);
    Some(((a.end - secs).max(a.start), (b.start + secs).min(b.end)))
}

/// Mono, first-differenced (the highs, where attacks are) energy in
/// frames of 4 ms every 2 ms from frame `a` on.
fn attack_energy(l: &[f32], r: &[f32], a: usize, b: usize, hop: usize) -> Vec<f64> {
    let mut e = Vec::new();
    let win = hop * 2;
    let mut j = a.max(1);
    while j + win <= b {
        let mut s = 0.0f64;
        for n in j..j + win {
            let d = (l[n] + r[n] - l[n - 1] - r[n - 1]) as f64 * 0.5;
            s += d * d;
        }
        e.push(s / win as f64);
        j += hop;
    }
    e
}

/// The attacks between `from` and `to` seconds into `l` and `r`: where
/// the highs rise at least 9 dB over the 100 ms before (the frame where
/// the rise peaks), as (frame, rise in dB).
fn attacks(l: &[f32], r: &[f32], rate: u32, from: f64, to: f64) -> Vec<(usize, f64)> {
    let n = l.len().min(r.len());
    let sr = rate.max(1) as f64;
    let hop = ((sr * 0.002) as usize).max(1);
    let look = 50; // frames of history: 100 ms
    let lo = (from * sr).max(0.0) as usize;
    let a = lo.saturating_sub(hop * (look + 2));
    let b = ((to * sr).max(0.0) as usize).min(n);
    if b <= a + hop * (look + 4) {
        return Vec::new();
    }
    let e = attack_energy(l, r, a, b, hop);
    let mut cands: Vec<(usize, f64)> = Vec::new();
    for j in look + 2..e.len() {
        let start = a.max(1) + j * hop;
        if start < lo {
            continue;
        }
        let base = e[j - look - 2..j - 2].iter().sum::<f64>() / look as f64;
        let rise = 10.0 * ((e[j] + 1e-12) / (base + 1e-12)).log10();
        if rise >= 9.0 && e[j] > 1e-8 {
            // Only the frame where the rise peaks counts.
            match cands.last_mut() {
                Some(c) if start - c.0 <= hop * 5 => {
                    if rise > c.1 {
                        *c = (start, rise);
                    }
                }
                _ => cands.push((start, rise)),
            }
        }
    }
    cands
}

/// Where a track marker should go near `at` (seconds into `l` and `r`,
/// 0.60): 10 ms before the first clear attack within `range` seconds of
/// it, such as the first hit of a hi-hat count-in. Of the attacks
/// (where the highs rise at least 9 dB over the 100 ms before) the
/// earliest clear one wins (a rise of [`CLEAR_ATTACK`] dB or more: a hit
/// out of a quieter moment), else the strongest. None when there is no
/// attack.
pub fn snap_to_attack(l: &[f32], r: &[f32], rate: u32, at: f64, range: f64) -> Option<f64> {
    let n = l.len().min(r.len());
    let sr = rate.max(1) as f64;
    let hop = ((sr * 0.002) as usize).max(1);
    let cands = attacks(l, r, rate, at - range, at + range);
    let clear = cands.iter().find(|c| c.1 >= CLEAR_ATTACK).copied();
    let strongest = cands
        .iter()
        .copied()
        .reduce(|a, b| if b.1 > a.1 { b } else { a });
    let (frame, _) = clear.or(strongest)?;
    // The attack's first sample: where the change first passes a quarter
    // of its largest in the frames around it.
    let from = frame.saturating_sub(hop * 2).max(1);
    let to = (frame + hop * 3).min(n);
    let d = |k: usize| ((l[k] + r[k] - l[k - 1] - r[k - 1]) * 0.5).abs();
    let peak = (from..to).map(d).fold(0.0f32, f32::max);
    let onset = (from..to).find(|&k| d(k) >= peak * 0.25).unwrap_or(frame);
    Some((onset as f64 / sr - 0.010).max(0.0))
}

/// The rise (dB over the 100 ms before) of a clear attack.
pub const CLEAR_ATTACK: f64 = 20.0;

/// The quietest point within `range` seconds of `at` (seconds into `l`
/// and `r`, 0.60): the middle of the quietest 10 ms.
pub fn snap_to_quiet(l: &[f32], r: &[f32], rate: u32, at: f64, range: f64) -> Option<f64> {
    let n = l.len().min(r.len());
    let sr = rate.max(1) as f64;
    let win = ((sr * 0.010) as usize).max(1);
    let hop = ((sr * 0.001) as usize).max(1);
    let a = ((at - range) * sr).max(0.0) as usize;
    let b = (((at + range) * sr).max(0.0) as usize).min(n);
    if b <= a + win {
        return None;
    }
    let mut best: Option<(f64, usize)> = None;
    let mut j = a;
    while j + win <= b {
        let s: f64 = (j..j + win)
            .map(|k| {
                let m = (l[k] + r[k]) as f64 * 0.5;
                let sd = (l[k] - r[k]) as f64 * 0.5;
                m * m + sd * sd
            })
            .sum();
        if best.is_none_or(|x| s < x.0) {
            best = Some((s, j));
        }
        j += hop;
    }
    best.map(|(_, j)| (j + win / 2) as f64 / sr)
}

// ---------------------------------------------------------------- undo

/// Undo and redo by whole project states (a project is a few kB), with a
/// label per step for the history list.
#[derive(Clone, Debug, Default)]
pub struct History {
    undo: Vec<(String, Project)>,
    redo: Vec<(String, Project)>,
}

pub const HISTORY_STEPS: usize = 200;

impl History {
    /// Record the state before an edit called `label`.
    pub fn push(&mut self, label: &str, before: &Project) {
        // A drag records once: the same label twice in a row within the
        // same gesture is the caller's choice; keep every step here.
        self.undo.push((label.to_string(), before.clone()));
        if self.undo.len() > HISTORY_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// The label of the step an undo would take back.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|x| x.0.as_str())
    }

    /// The label of the step a redo would do again.
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|x| x.0.as_str())
    }

    /// How many steps an undo can take back.
    pub fn depth(&self) -> usize {
        self.undo.len()
    }

    /// Rename the last step (a gesture that went on: "Weight 40 -> 55").
    pub fn relabel_last(&mut self, label: &str) {
        if let Some(l) = self.undo.last_mut() {
            l.0 = label.to_string();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Step back: give the current state, get the one to show.
    pub fn undo(&mut self, current: &Project) -> Option<Project> {
        let (label, p) = self.undo.pop()?;
        self.redo.push((label, current.clone()));
        Some(p)
    }

    pub fn redo(&mut self, current: &Project) -> Option<Project> {
        let (label, p) = self.redo.pop()?;
        self.undo.push((label, current.clone()));
        Some(p)
    }

    /// The steps, oldest first: (label, done). The undone ones follow.
    pub fn list(&self) -> Vec<(String, bool)> {
        let mut v: Vec<(String, bool)> = self.undo.iter().map(|(l, _)| (l.clone(), true)).collect();
        v.extend(self.redo.iter().rev().map(|(l, _)| (l.clone(), false)));
        v
    }

    /// Go to the state after step `n` of `list` (n = 0: before them all).
    pub fn jump(&mut self, current: &Project, n: usize) -> Option<Project> {
        let mut cur = current.clone();
        let mut moved = false;
        while self.undo.len() > n {
            cur = self.undo(&cur)?;
            moved = true;
        }
        while self.undo.len() < n {
            cur = self.redo(&cur)?;
            moved = true;
        }
        moved.then_some(cur)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proj(n: usize) -> (Project, Lengths) {
        let mut p = Project::default();
        for i in 0..n {
            p.tracks.push(Track {
                file: format!("/x/{i}.wav"),
                gap: if i == 0 { 0.0 } else { 2.0 },
                ..Default::default()
            });
        }
        let lens = Lengths::from_files(&p, vec![vec![60.0]; n]);
        (p, lens)
    }

    fn lens_of(p: &Project) -> Lengths {
        let files = p
            .tracks
            .iter()
            .map(|t| vec![60.0; 1 + t.clips.len()])
            .collect();
        Lengths::from_files(p, files)
    }

    #[test]
    fn layout_gaps_crossfades_and_markers() {
        let (mut p, lens) = proj(3);
        p.tracks[2].crossfade = 3.0;
        p.tracks[1].marker = -0.5;
        let l = layout(&p, &lens);
        assert_eq!(l.tracks[0].start, 0.0);
        assert_eq!(l.tracks[1].start, 62.0);
        assert_eq!(l.tracks[1].pregap, 60.0);
        assert_eq!(l.tracks[1].index1, 61.5);
        assert_eq!(l.tracks[2].start, 119.0);
        assert_eq!(l.total, 179.0);
        assert_eq!(l.clip_at(120.0), Some(2));
        assert_eq!(l.clip_at(61.0), None);
    }

    #[test]
    fn moving_and_overlapping_with_undo() {
        let (mut p, lens) = proj(2);
        let mut h = History::default();
        h.push("Move", &p);
        move_clip(&mut p, &lens, 1, 0, -5.0);
        // 2 s gap minus 5 s is a 3 s crossfade.
        assert_eq!(p.tracks[1].gap, 0.0);
        assert_eq!(p.tracks[1].crossfade, 3.0);
        assert_eq!(layout(&p, &lens).tracks[1].start, 57.0);
        h.push("Move", &p);
        move_clip(&mut p, &lens, 1, 0, -100.0);
        // Never more than the shorter neighbour.
        assert_eq!(p.tracks[1].crossfade, 60.0);
        let back = h.undo(&p).unwrap();
        assert_eq!(back.tracks[1].crossfade, 3.0);
        let first = h.undo(&back).unwrap();
        assert_eq!(first.tracks[1].gap, 2.0);
        assert!(!h.can_undo());
        let again = h.redo(&first).unwrap();
        assert_eq!(again.tracks[1].crossfade, 3.0);
        assert_eq!(h.list().len(), 2);
        assert_eq!(h.list()[1], ("Move".to_string(), false));
        let end = h.jump(&again, 2).unwrap();
        assert_eq!(end.tracks[1].crossfade, 60.0);
        // The first track never overlaps anything.
        move_clip(&mut p, &lens, 0, 0, -3.0);
        assert_eq!(p.tracks[0].gap, 0.0);
    }

    #[test]
    fn reorder_split_trim_and_join() {
        let (mut p, _) = proj(3);
        p.tracks[0].title = "A".into();
        assert!(reorder_track(&mut p, 0, 2));
        assert_eq!(p.tracks[2].title, "A");
        let lens = lens_of(&p);
        // The old second track is first now (with its 2 s gap): track 1
        // starts at 64. Split it at 94.
        let (t, c) = split(&mut p, &lens, 94.0).unwrap();
        assert_eq!((t, c), (1, 1));
        assert_eq!(p.tracks[1].end, 30.0);
        assert_eq!(p.tracks[1].clips[0].start, 30.0);
        let lens = lens_of(&p);
        let l = layout(&p, &lens);
        // Seamless: the same total and the second half right after.
        assert_eq!(l.total, 184.0);
        assert_eq!(l.clips[2].start, 94.0);
        // Trim the second half's start: the audio stays in place.
        trim(&mut p, &lens, 1, 1, Edge::Start, 4.0);
        let lens = lens_of(&p);
        let l = layout(&p, &lens);
        assert_eq!(p.tracks[1].clips[0].start, 34.0);
        assert_eq!(l.clips[2].start, 98.0);
        // Trim the first half's end: what follows moves up.
        trim(&mut p, &lens, 1, 0, Edge::End, -10.0);
        let l = layout(&p, &lens_of(&p));
        assert_eq!(p.tracks[1].end, 20.0);
        assert_eq!(l.clips[2].start, 88.0);
        // Swap the two clips.
        assert!(swap_clips(&mut p, 1, 0));
        assert_eq!(p.tracks[1].start, 34.0);
        assert_eq!(p.tracks[1].clips[0].start, 0.0);
        assert!(remove_clip(&mut p, 1, 1));
        assert!(p.tracks[1].clips.is_empty());
    }

    #[test]
    fn snapping_markers_and_indexes() {
        let (mut p, lens) = proj(2);
        let s = Snap::default();
        // CD frames: 1/75 s.
        assert!((snap(1.004, &s, &[], 0.0) - 1.0).abs() < 1e-12);
        assert!((snap(1.01, &s, &[], 0.0) * 75.0 - 75.75f64.round()).abs() < 1e-9);
        // An edge within reach wins.
        assert_eq!(snap(61.9, &s, &[62.0], 0.2), 62.0);
        let g = Snap {
            grid: Some(0.5),
            cd_frames: false,
            edges: false,
        };
        assert_eq!(snap(1.3, &g, &[62.0], 0.2), 1.5);
        set_marker(&mut p, &lens, 1, 61.0);
        assert_eq!(p.tracks[1].marker, -1.0);
        // Never before the end of the previous track.
        set_marker(&mut p, &lens, 1, 10.0);
        assert_eq!(p.tracks[1].marker, -2.0);
        // A hidden track: track 1's start later than its audio.
        set_marker(&mut p, &lens, 0, 12.35);
        assert!((p.tracks[0].marker - 12.346667).abs() < 1e-5);
        assert_eq!(add_index(&mut p, &lens, 30.0), Some(0));
        assert!((p.tracks[0].indexes[0] - 17.653333).abs() < 1e-5);
    }

    #[test]
    fn curves_join_and_outer_fades() {
        let rate = 1000;
        // A butt join with 10 ms fades of a linear curve.
        let mut out = (vec![1.0f32; 100], vec![1.0f32; 100]);
        let c = Clip {
            pre: 0.05,
            fade: 0.01,
            curve: Curve::Linear,
            ..Default::default()
        };
        join(&mut out, (vec![1.0; 100], vec![1.0; 100]), rate, &c);
        assert_eq!(out.0.len(), 250);
        assert!(out.0[99] < 0.1 && out.0[89] > 0.9);
        assert_eq!(out.0[120], 0.0);
        assert!(out.0[150] < 0.1 && out.0[160] > 0.9);
        // An equal power crossfade keeps the power of uncorrelated noise.
        let mut out = (vec![0.5f32; 100], vec![0.5f32; 100]);
        let c = Clip {
            pre: -0.04,
            curve: Curve::Smooth,
            ..Default::default()
        };
        join(&mut out, (vec![0.5; 100], vec![0.5; 100]), rate, &c);
        assert_eq!(out.0.len(), 160);
        // Correlated material gains up to 3 dB in the middle (equal power).
        assert!((out.0[80] - 0.5 * std::f32::consts::SQRT_2).abs() < 0.02);
        let t = Track {
            fade_in: 0.01,
            fade_out: 0.02,
            curve_out: Curve::Log,
            ..Default::default()
        };
        let (mut l, mut r) = (vec![1.0f32; 100], vec![1.0f32; 100]);
        outer_fades(&mut l, &mut r, rate, &t);
        assert!(l[0] < 0.1 && l[10] == 1.0 && l[95] < 0.1 && l[99] < 0.01);
    }

    #[test]
    fn composing_a_split_track_is_seamless() {
        let dir = std::env::temp_dir().join(format!("nmlab-tl-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let (l, r) = crate::presets::test_mix(44100.0, 3.0);
        let f = dir.join("mix.wav");
        crate::wav::write_file(
            &f,
            44100,
            &[&l, &r],
            crate::wav::SampleFormat::Float32,
            &Default::default(),
        )
        .unwrap();
        let mut p = Project::default();
        p.tracks.push(Track {
            file: f.to_string_lossy().to_string(),
            start: 0.5,
            gap: 0.0,
            ..Default::default()
        });
        let (a, b, rate) = compose_track(&p, 0).unwrap();
        assert_eq!(rate, 44100);
        assert_eq!(a.len(), l.len() - 22050);
        assert_eq!(&a[..], &l[22050..]);
        let lens = Lengths::from_files(&p, vec![vec![3.0]]);
        split(&mut p, &lens, 1.0).unwrap();
        let (a2, b2, _) = compose_track(&p, 0).unwrap();
        assert_eq!(a2, a);
        assert_eq!(b2, b);
        // Gain on the second clip only.
        set_gain(&mut p, 0, 1, -6.0);
        let (a3, _, _) = compose_track(&p, 0).unwrap();
        assert_eq!(a3[100], a[100]);
        let k = a.len() - 100;
        assert!((a3[k] - a[k] * 0.501187).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repair_removes_a_planted_click() {
        let rate = 44100;
        let (mut l, mut r) = crate::presets::test_mix(rate as f32, 1.0);
        for v in l.iter_mut().chain(r.iter_mut()) {
            *v *= 0.3;
        }
        l[20000] = 0.95;
        r[20000] = -0.95;
        let rep = Repair {
            declick: 60.0,
            ..Default::default()
        };
        let (a, b) = repair_clip(&l, &r, rate, &rep, None);
        assert_eq!(a.len(), l.len());
        assert!(
            a[20000].abs() < 0.6 && b[20000].abs() < 0.6,
            "{} {}",
            a[20000],
            b[20000]
        );
    }

    #[test]
    fn track_markers_add_move_and_follow_a_trim() {
        let (mut p, lens) = proj(2);
        // Track 2 runs 62 to 122 s.
        assert_eq!(
            add_track_marker(&mut p, &lens, 62.2),
            None,
            "too near the start"
        );
        assert_eq!(add_track_marker(&mut p, &lens, 102.477), Some((1, 0)));
        assert_eq!(add_track_marker(&mut p, &lens, 80.0), Some((1, 0)));
        assert_eq!(add_track_marker(&mut p, &lens, 80.2), None, "on a marker");
        let at: Vec<f64> = p.tracks[1].markers.iter().map(|m| m.at).collect();
        assert_eq!(at.len(), 2);
        assert!((at[0] - 18.0).abs() < 1e-9 && (at[1] - 40.477).abs() < 1e-9);
        // Moving keeps the order and the track.
        move_track_marker(&mut p, &lens, 1, 0, 200.0);
        assert!((p.tracks[1].markers[0].at - 39.977).abs() < 1e-9);
        move_track_marker(&mut p, &lens, 1, 1, 0.0);
        assert!((p.tracks[1].markers[1].at - 40.477).abs() < 1e-9);
        // Trimming the first clip's start keeps the markers on the audio.
        p.tracks[1].markers[1].at = 50.0;
        trim(&mut p, &lens, 1, 0, Edge::Start, 2.0);
        assert!((p.tracks[1].markers[0].at - 37.977).abs() < 1e-9);
        assert!((p.tracks[1].markers[1].at - 48.0).abs() < 1e-9);
        // The album numbers follow.
        assert_eq!(p.songs().len(), 4);
        assert_eq!(p.song_number(1, 2), 4);
        // Songs on the timeline and the joins to listen across.
        let lay = layout(&p, &lens);
        let v = song_spans(&p, &lay);
        assert_eq!(v.len(), 4);
        assert_eq!((v[0].start, v[0].end), (0.0, 60.0));
        let s2 = lay.tracks[1].start;
        assert!(
            (v[2].start - (s2 + 37.977)).abs() < 1e-9
                && (v[3].end - lay.tracks[1].end).abs() < 1e-9
        );
        let (a, b) = join_range(&p, &lay, 1, 0, 5.0).unwrap();
        assert!((a - (s2 + 32.977)).abs() < 1e-9 && (b - (s2 + 42.977)).abs() < 1e-9);
        // Across a track change the gap is heard too.
        let (a, b) = join_range(&p, &lay, 0, 0, 5.0).unwrap();
        assert!((a - 55.0).abs() < 1e-9 && (b - (s2 + 5.0)).abs() < 1e-9);
        assert_eq!(join_range(&p, &lay, 1, 2, 5.0), None);
    }

    /// The count-in of the owner's song (hi-hats while the chord before
    /// rings out): a rough marker lands 10 ms before its first hit, from
    /// before or after it; the quietest point is found too.
    #[test]
    fn markers_snap_to_the_attack_and_to_quiet() {
        let rate = 44100;
        let (l, r, starts) = crate::presets::test_songs(rate as f32, &[6.0, 4.0]);
        let truth = starts[1] as f64 / rate as f64;
        for rough in [truth - 0.6, truth + 0.3, truth + 0.9, truth - 0.95] {
            let s = snap_to_attack(&l, &r, rate, rough, 1.0).unwrap();
            let found: Vec<(f64, f64)> = attacks(&l, &r, rate, rough - 1.0, rough + 1.0)
                .iter()
                .map(|c| (c.0 as f64 / rate as f64, c.1))
                .collect();
            assert!(
                (s - (truth - 0.010)).abs() < 0.0015,
                "{rough}: {s} for {truth}; {found:?}"
            );
        }
        // No attack in silence.
        let z = vec![0.0f32; 44100 * 3];
        assert_eq!(snap_to_attack(&z, &z, rate, 1.5, 1.0), None);
        // The quietest 10 ms: a hole planted in the music.
        let (mut l, mut r) = (l, r);
        let hole = (2.3 * rate as f64) as usize;
        for k in hole..hole + 882 {
            l[k] *= 0.001;
            r[k] *= 0.001;
        }
        let q = snap_to_quiet(&l, &r, rate, 2.1, 0.5).unwrap();
        assert!((q - (2.3 + 0.01)).abs() < 0.006, "{q}");
    }
}

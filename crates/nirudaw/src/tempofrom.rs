//! 1.11.0 tempo-from: TEMPO MAP FROM TRACK. The project's tempo map
//! built from the playing on one or more tracks (a band backtrack, or the
//! percussion summed: "TOM L,TOM R,CONGAS"), long ones too (a 47 minute
//! album session is read in pieces, never whole).
//!
//! **What it keeps.** The bars and the meter: every count of the old map
//! over the range is one count of the playing, so bar 37 is still bar 37
//! and the parts and songs stay valid. Only the time of each bar line
//! changes, onto the downbeat that was played.
//!
//! **How the playing is followed.** The hits of the guide (`warp::detect`
//! as DRUMS) are followed count by count from the range's start, where
//! the playing's offset to the old grid is measured first (a song played
//! a steady 30 ms ahead starts 30 ms ahead): each count is predicted from
//! the one before (offset and drift, a phase-locked loop), and the
//! strongest hit near the prediction is that count as played (none:
//! nothing was played there, the loop runs on). The counts as played are
//! then smoothed with a robust local line over SMOOTHING bars (a human
//! wobble or a fill does not pull the click; a gradual change is followed
//! without lag; a stray hit does not count).
//!
//! **The map.** One tempo point per bar, and per count in a bar where the
//! smoothed playing really moves inside it (more than `BEAT_MOVE_S`). A
//! bar whose tempo is within `SAME_BPM` of the one before, and that keeps
//! its bar line within `KEEP_S`, writes no point. The tempo outside the
//! range stays: EDGES says where the playing is joined to it, either the
//! bar before and the bar after the range (default: the range's first
//! and last bar lines land on the playing, the bar before and the bar
//! after take up the difference), or the first and last bar of the range
//! (the range's edges stay where they sound). Everything after the range
//! keeps its seconds and its bars.
//!
//! **What moves when it is applied** (`Op::Retime`, as any tempo change):
//! audio clips keep their seconds; MIDI clips, notes, markers, parts,
//! songs, lyrics and chords keep their bars and beats (so they move in
//! seconds with the new map; `midi_moved` says how far).
use crate::model::{ClipData, Project, TempoPoint, Time, TimeMode};
use crate::tempo::TempoMap;
use std::path::Path;

/// SMOOTHING's default (bars).
pub const SMOOTH_BARS: f64 = 4.0;
/// A count inside a bar gets its own point where the smoothed playing
/// is this far (seconds) from the bar's steady tempo.
pub const BEAT_MOVE_S: f64 = 0.004;
/// A bar's tempo this close to the one before writes no point...
pub const SAME_BPM: f64 = 0.2;
/// ...when its bar line stays this close (seconds) to the playing.
pub const KEEP_S: f64 = 0.0005;
/// The guide is read in pieces of this length (seconds), with `PAD_S`
/// more on each side.
const CHUNK_S: f64 = 30.0;
const PAD_S: f64 = 1.0;
const EPS: f64 = 1e-6;

/// Where the new map joins the old one (EDGES).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Edges {
    /// The bar before and the bar after the range take up the difference;
    /// the range's first and last bar lines land on the playing.
    #[default]
    Outside,
    /// The first and last bar of the range take it up; the range's edges
    /// keep their time.
    Inside,
}

/// EDGES' names (`Edges::of`).
pub const EDGES: [&str; 2] = ["THE BAR BEFORE AND AFTER", "THE FIRST AND LAST BAR"];

impl Edges {
    pub fn of(i: usize) -> Edges {
        if i == 1 {
            Edges::Inside
        } else {
            Edges::Outside
        }
    }
}

/// TEMPO MAP FROM TRACK's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Bars the playing is smoothed over (0: every count as played).
    pub smooth_bars: f64,
    pub edges: Edges,
    /// The hits' SENSITIVITY (0..1).
    pub sens: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            smooth_bars: SMOOTH_BARS,
            edges: Edges::Outside,
            sens: 0.5,
        }
    }
}

/// A hit of the guide: its time (seconds of the project) and its peak.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Onset {
    pub t: f64,
    pub s: f32,
}

/// The audio clips of `tracks` as they play over project samples
/// `s0..s1`, summed (each clip's channels averaged; muted clips left
/// out). Tracks without audio there give silence.
pub fn read_sum(
    dir: &Path,
    p: &Project,
    tracks: &[u32],
    s0: u64,
    s1: u64,
) -> Result<Vec<f32>, String> {
    use crate::engine::media::Media;
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let len = s1.saturating_sub(s0) as usize;
    let mut out = vec![0.0f32; len];
    for t in p.tracks.iter().filter(|t| tracks.contains(&t.id)) {
        for c in t.clips.iter().filter(|c| !c.mute) {
            let ClipData::Audio { frames, .. } = &c.data else {
                continue;
            };
            let Some(k) = c.audio() else { continue };
            let cs = tm.beat_to_sample(c.start).round().max(0.0) as u64;
            let (a, b) = (cs.max(s0), (cs + frames).min(s1));
            if b <= a {
                continue;
            }
            let m = Media::open(&dir.join(&k.file))?;
            let ch = m.channels.clamp(1, 2);
            for f in a..b {
                let src = k.src + (f - cs);
                let v = (0..ch).map(|c| m.sample(src, c)).sum::<f32>() / ch as f32;
                if v.is_finite() {
                    out[(f - s0) as usize] += v;
                }
            }
        }
    }
    Ok(out)
}

/// The hits of the guide `tracks` over project samples `s0..s1` (in
/// pieces: a long track is never read whole), in time order.
pub fn onsets(
    dir: &Path,
    p: &Project,
    tracks: &[u32],
    s0: u64,
    s1: u64,
    sens: f32,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<Onset>, String> {
    let rate = p.sample_rate.max(1);
    let chunk = (CHUNK_S * rate as f64) as u64;
    let pad = (PAD_S * rate as f64) as u64;
    let peak_len = (0.010 * rate as f64) as usize;
    let mut out: Vec<Onset> = Vec::new();
    let mut c0 = s0;
    while c0 < s1 {
        let c1 = (c0 + chunk).min(s1);
        let (r0, r1) = (c0.saturating_sub(pad).max(s0), (c1 + pad).min(s1));
        let x = read_sum(dir, p, tracks, r0, r1)?;
        let hits = crate::warp::detect(&x, rate, crate::warp::Source::Drums, sens);
        for a in hits {
            let at = r0 + a;
            if at < c0 || at >= c1 {
                continue;
            }
            let i = a as usize;
            let s = x[i..(i + peak_len).min(x.len())]
                .iter()
                .fold(0.0f32, |m, v| m.max(v.abs()));
            out.push(Onset {
                t: at as f64 / rate as f64,
                s,
            });
        }
        progress(((c1 - s0) as f64 / (s1 - s0).max(1) as f64) as f32);
        c0 = c1;
    }
    Ok(out)
}

/// A count of the old map over the range: its beat, when it sounds in the
/// old map, the hit found for it (seconds; None: nothing played there)
/// and where the smoothed playing has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pulse {
    pub beat: f64,
    pub old: f64,
    pub meas: Option<f64>,
    pub fit: f64,
}

/// The counts of `tm` from bar line `b0` to bar line `b1` (both in).
fn counts(tm: &TempoMap, b0: f64, b1: f64) -> Vec<(f64, f64)> {
    let mut v = Vec::new();
    let mut b = b0;
    loop {
        v.push((b, tm.beat_to_secs(b)));
        if b >= b1 - EPS {
            break;
        }
        b = (b + tm.count_len(b)).min(b1);
    }
    v
}

/// The strongest onset near `pred` (within `w` seconds), its closeness
/// weighed over `sd` seconds.
fn best_near(on: &[Onset], pred: f64, w: f64, sd: f64) -> Option<f64> {
    let i = on.partition_point(|o| o.t < pred - w);
    let mut best: Option<(f64, f64)> = None;
    for o in on[i..].iter().take_while(|o| o.t <= pred + w) {
        let d = (o.t - pred) / sd;
        let score = o.s as f64 * (-0.5 * d * d).exp();
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, o.t));
        }
    }
    best.map(|b| b.1)
}

fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    })
}

/// Follow the playing `on` (in time order) count by count over old bar
/// lines `b0..b1` of `tm`, smoothed over `smooth_bars`.
pub fn follow(on: &[Onset], tm: &TempoMap, b0: f64, b1: f64, smooth_bars: f64) -> Vec<Pulse> {
    let cs = counts(tm, b0, b1);
    let n = cs.len();
    if n == 0 {
        return Vec::new();
    }
    let per = |k: usize| -> f64 {
        if k + 1 < n {
            cs[k + 1].1 - cs[k].1
        } else if k > 0 {
            cs[k].1 - cs[k - 1].1
        } else {
            60.0 / tm.bpm_at(cs[k].0)
        }
    };
    // The playing's offset at the start: the median over the first four
    // bars (at least 8 counts) of the strongest hit near each count.
    let first = n.min(((4.0 * tm.bar_len(b0) / tm.count_len(b0)).round() as usize).max(8));
    let mut offs: Vec<f64> = (0..first)
        .filter_map(|k| best_near(on, cs[k].1, 0.25 * per(k), 0.1 * per(k)).map(|t| t - cs[k].1))
        .collect();
    let mut o = median(&mut offs).unwrap_or(0.0);
    // The loop: offset `o` and its change per count `v`.
    let mut v = 0.0f64;
    let mut meas: Vec<Option<f64>> = Vec::with_capacity(n);
    for k in 0..n {
        let p = per(k);
        let pred = cs[k].1 + o + v;
        let m = best_near(on, pred, 0.18 * p, 0.08 * p);
        match m {
            Some(t) => {
                let e = t - pred;
                o += v + 0.35 * e;
                v = (v + 0.05 * e).clamp(-0.03 * p, 0.03 * p);
            }
            None => o += v,
        }
        meas.push(m);
    }
    let d: Vec<Option<f64>> = (0..n).map(|k| meas[k].map(|t| t - cs[k].1)).collect();
    let fit = smooth(&d, tm, &cs, smooth_bars);
    (0..n)
        .map(|k| Pulse {
            beat: cs[k].0,
            old: cs[k].1,
            meas: meas[k],
            fit: cs[k].1 + fit[k],
        })
        .collect()
}

/// The offsets `d` (None: no hit) smoothed: a robust local line over
/// `bars` bars around each count (tricube weights, two bisquare passes);
/// 0 bars: each as played, the gaps filled in straight lines.
fn smooth(d: &[Option<f64>], tm: &TempoMap, cs: &[(f64, f64)], bars: f64) -> Vec<f64> {
    let n = d.len();
    let known: Vec<usize> = (0..n).filter(|k| d[*k].is_some()).collect();
    if known.is_empty() {
        return vec![0.0; n];
    }
    let interp = |vals: &dyn Fn(usize) -> f64| -> Vec<f64> {
        (0..n)
            .map(|k| {
                let i = known.partition_point(|j| *j < k);
                match (i.checked_sub(1).map(|i| known[i]), known.get(i).copied()) {
                    (_, Some(b)) if b == k => vals(k),
                    (Some(a), Some(b)) => {
                        let t = (k - a) as f64 / (b - a) as f64;
                        vals(a) + (vals(b) - vals(a)) * t
                    }
                    (Some(a), None) => vals(a),
                    (None, Some(b)) => vals(b),
                    (None, None) => 0.0,
                }
            })
            .collect()
    };
    if bars <= 0.0 {
        return interp(&|k| d[k].unwrap_or(0.0));
    }
    let half: Vec<usize> = cs
        .iter()
        .map(|(b, _)| {
            let per_bar = tm.bar_len(*b) / tm.count_len(*b);
            ((bars * per_bar / 2.0).round() as usize).max(1)
        })
        .collect();
    let mut rw = vec![1.0f64; n];
    let mut fit = vec![0.0f64; n];
    for pass in 0..3 {
        for k in 0..n {
            let h = half[k];
            let (a, b) = (k.saturating_sub(h), (k + h + 1).min(n));
            let (mut sw, mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0, 0.0);
            let mut pts = 0;
            for j in a..b {
                let Some(y) = d[j] else { continue };
                let u = (j as f64 - k as f64) / (h as f64 + 1.0);
                let w = (1.0 - u.abs().powi(3)).powi(3) * rw[j];
                if w <= 0.0 {
                    continue;
                }
                let x = j as f64 - k as f64;
                sw += w;
                sx += w * x;
                sy += w * y;
                sxx += w * x * x;
                sxy += w * x * y;
                pts += 1;
            }
            fit[k] = if sw <= 1e-12 {
                f64::NAN
            } else {
                let den = sw * sxx - sx * sx;
                if pts >= 3 && den.abs() > 1e-9 * sw * sw {
                    let slope = (sw * sxy - sx * sy) / den;
                    (sy - slope * sx) / sw
                } else {
                    sy / sw
                }
            };
        }
        if pass == 2 {
            break;
        }
        let mut res: Vec<f64> = known
            .iter()
            .filter(|k| fit[**k].is_finite())
            .map(|k| (d[*k].unwrap() - fit[*k]).abs())
            .collect();
        let s = median(&mut res).unwrap_or(0.0).max(0.0005);
        for k in &known {
            let r = if fit[*k].is_finite() {
                (d[*k].unwrap() - fit[*k]) / (6.0 * s)
            } else {
                0.0
            };
            rw[*k] = if r.abs() >= 1.0 {
                0.0
            } else {
                (1.0 - r * r).powi(2)
            };
        }
    }
    // Counts with nothing near enough to fit (a long silence) take the
    // line between the fitted ones either side.
    let ok: Vec<usize> = (0..n).filter(|k| fit[*k].is_finite()).collect();
    if ok.len() == n {
        return fit;
    }
    if ok.is_empty() {
        return interp(&|k| d[k].unwrap_or(0.0));
    }
    (0..n)
        .map(|k| {
            if fit[k].is_finite() {
                return fit[k];
            }
            let i = ok.partition_point(|j| *j < k);
            match (i.checked_sub(1).map(|i| ok[i]), ok.get(i).copied()) {
                (Some(a), Some(b)) => fit[a] + (fit[b] - fit[a]) * (k - a) as f64 / (b - a) as f64,
                (Some(a), None) => fit[a],
                (None, Some(b)) => fit[b],
                (None, None) => 0.0,
            }
        })
        .collect()
}

/// The range `a..b` (beats) widened to whole bars of `tm`.
pub fn bar_range(tm: &TempoMap, a: f64, b: f64) -> (f64, f64) {
    let b0 = tm.bar_start(tm.bar_of(a.max(0.0)).0);
    let b1 = tm.next_bar_line(b.max(b0 + 1e-6));
    (b0, b1)
}

/// The new tempo map: `time` with the counts `pulses` (old bar lines
/// `b0..b1`) laid on the smoothed playing, joined as `edges` says.
/// Err: why not (a ramp running into a join, a map that would run
/// backwards).
pub fn new_time(time: &Time, rate: u32, pulses: &[Pulse], edges: Edges) -> Result<Time, String> {
    let tm = TempoMap::new(time, rate);
    let (Some(first), Some(last)) = (pulses.first(), pulses.last()) else {
        return Err("Tempo map from track: nothing to follow".into());
    };
    if pulses.len() < 2 {
        return Err("Tempo map from track: the range is too short".into());
    }
    let (b0, b1) = (first.beat, last.beat);
    let bar_no = |b: f64| tm.bar_of(b).0 + 1;
    let (bar0, _, _) = tm.bar_of(b0);
    let outside = edges == Edges::Outside;
    let j0 = if outside && bar0 > 0 {
        tm.bar_start(bar0 - 1)
    } else {
        b0
    };
    let j1 = if outside {
        tm.bar_start(tm.bar_of(b1).0 + 1)
    } else {
        b1
    };
    // A ramp running into the start of the join would end elsewhere.
    let gov = |b: f64| time.tempo.iter().rev().find(|t| t.beat <= b + EPS).copied();
    if let Some(g) = gov(j0) {
        let next = time.tempo.iter().find(|t| t.beat > j0 + EPS);
        if g.ramp && g.beat < j0 - EPS && next.is_some() {
            return Err(format!(
                "Tempo map from track: a tempo ramp runs into bar {}; start the range after it",
                bar_no(j0)
            ));
        }
    }
    // The bar lines and where they go: (beat, seconds).
    let is_bar = |b: f64| {
        let (_, c, f) = tm.bar_of(b);
        c == 0 && f < 1e-6
    };
    let mut bounds: Vec<(f64, f64)> = vec![(j0, tm.beat_to_secs(j0))];
    let bar_idx: Vec<usize> = (0..pulses.len())
        .filter(|k| is_bar(pulses[*k].beat) || *k == 0 || *k + 1 == pulses.len())
        .collect();
    for w in bar_idx.windows(2) {
        let (ka, kb) = (w[0], w[1]);
        let at = |k: usize| -> f64 {
            let edge = k == 0 || k + 1 == pulses.len();
            if edge && !outside {
                pulses[k].old
            } else {
                pulses[k].fit
            }
        };
        let (ba, ta) = (pulses[ka].beat, at(ka));
        let (bb, tb) = (pulses[kb].beat, at(kb));
        if ka == 0 && (ba - j0).abs() > EPS {
            bounds.push((ba, ta));
        }
        // Counts inside the bar where the playing moves within it.
        let inner = (ka + 1..kb).any(|k| {
            let steady = ta + (pulses[k].beat - ba) / (bb - ba) * (tb - ta);
            (pulses[k].fit - steady).abs() > BEAT_MOVE_S
        });
        if inner {
            for p in &pulses[ka + 1..kb] {
                bounds.push((p.beat, p.fit));
            }
        }
        bounds.push((bb, tb));
    }
    if (j1 - b1).abs() > EPS {
        bounds.push((j1, tm.beat_to_secs(j1)));
    }
    if bounds.windows(2).any(|w| w[1].1 <= w[0].1 + 1e-4) {
        return Err(
            "Tempo map from track: the playing found runs backwards (too few hits on the counts?)"
                .into(),
        );
    }
    // One point per stretch, unless the tempo before goes on close enough.
    let mut pts: Vec<TempoPoint> = Vec::new();
    let mut cur: Option<f64> = None;
    let mut t = bounds[0].1;
    for (i, w) in bounds.windows(2).enumerate() {
        let ((ba, _), (bb, tb)) = (w[0], w[1]);
        let last_one = i + 2 == bounds.len();
        let ideal = 60.0 * (bb - ba) / (tb - t);
        if let Some(c) = cur {
            let end = t + 60.0 * (bb - ba) / c;
            if !last_one && (ideal - c).abs() < SAME_BPM && (end - tb).abs() < KEEP_S {
                t = end;
                continue;
            }
        }
        pts.push(TempoPoint {
            beat: ba,
            bpm: ideal.clamp(10.0, 400.0),
            ramp: false,
        });
        cur = Some(ideal);
        t = tb;
    }
    // The old map before the join and from its end on.
    let mut tempo: Vec<TempoPoint> = time
        .tempo
        .iter()
        .filter(|x| x.beat < j0 - EPS)
        .copied()
        .collect();
    tempo.extend(pts);
    if !time.tempo.iter().any(|x| (x.beat - j1).abs() <= EPS) {
        let g = gov(j1);
        tempo.push(TempoPoint {
            beat: j1,
            bpm: tm.bpm_at(j1),
            ramp: g.is_some_and(|g| g.ramp),
        });
    }
    tempo.extend(time.tempo.iter().filter(|x| x.beat >= j1 - EPS).copied());
    tempo.dedup_by(|b, a| (a.bpm - b.bpm).abs() < 1e-9 && !a.ramp && !b.ramp);
    if tempo.first().is_none_or(|x| x.beat > EPS) {
        let b = tempo.first().map_or(120.0, |x| x.bpm);
        tempo.insert(
            0,
            TempoPoint {
                beat: 0.0,
                bpm: b,
                ramp: false,
            },
        );
    }
    Ok(Time {
        mode: TimeMode::Bars,
        tempo,
        meter: time.meter.clone(),
    })
}

/// How well a grid fits the playing: the counts' hits against it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fit {
    /// Counts with a hit.
    pub hits: usize,
    /// The distance from the grid (ms): median and 90th percentile.
    pub p50: f64,
    pub p90: f64,
    /// The mean signed offset (ms) in the first and the last third: a
    /// grid that drifts from the playing has them apart.
    pub first: f64,
    pub last: f64,
}

/// The counts' hits of `pulses` against the counts of `tm` (the old map
/// or the new one).
pub fn fit_of(pulses: &[Pulse], tm: &TempoMap) -> Fit {
    let offs: Vec<f64> = pulses
        .iter()
        .filter_map(|p| p.meas.map(|m| (m - tm.beat_to_secs(p.beat)) * 1000.0))
        .collect();
    let n = offs.len();
    if n == 0 {
        return Fit::default();
    }
    let mut abs: Vec<f64> = offs.iter().map(|x| x.abs()).collect();
    abs.sort_by(|a, b| a.total_cmp(b));
    let q = |f: f64| abs[((n - 1) as f64 * f).round() as usize];
    let third = (n / 3).max(1);
    let mean = |s: &[f64]| s.iter().sum::<f64>() / s.len().max(1) as f64;
    Fit {
        hits: n,
        p50: q(0.5),
        p90: q(0.9),
        first: mean(&offs[..third]),
        last: mean(&offs[n - third..]),
    }
}

/// How far the MIDI moves under the new map, per track with notes that
/// move (half a millisecond or more): (track, notes, least ms, most ms).
pub fn midi_moved(p: &Project, new: &Time) -> Vec<(String, usize, f64, f64)> {
    let ot = TempoMap::new(&p.time, p.sample_rate);
    let nt = TempoMap::new(new, p.sample_rate);
    let mut out = Vec::new();
    for t in &p.tracks {
        let (mut lo, mut hi, mut n) = (f64::MAX, f64::MIN, 0usize);
        for c in &t.clips {
            let Some(m) = c.midi() else { continue };
            for note in &m.notes {
                let b = c.start + note.0;
                let d = (nt.beat_to_secs(b) - ot.beat_to_secs(b)) * 1000.0;
                lo = lo.min(d);
                hi = hi.max(d);
                n += 1;
            }
        }
        if n > 0 && (lo.abs() >= 0.5 || hi.abs() >= 0.5) {
            out.push((t.name.clone(), n, lo, hi));
        }
    }
    out
}

/// What `midi_moved` found, in words ("4T DARKNESS notes moved by -38 to
/// +12 ms").
pub fn midi_words(m: &[(String, usize, f64, f64)]) -> Vec<String> {
    m.iter()
        .map(|(name, _, lo, hi)| format!("{name} notes moved by {lo:+.0} to {hi:+.0} ms"))
        .collect()
}

/// A finished analysis over one range.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// The range, whole bars (old beats).
    pub range: (f64, f64),
    pub pulses: Vec<Pulse>,
    pub time: Time,
    pub before: Fit,
    pub after: Fit,
    /// The tempo points the new map has in the range (and the joins).
    pub points: usize,
    /// The slowest and fastest tempo written.
    pub bpm: (f64, f64),
}

impl Found {
    /// The summary line: bars, tempo, and the fit before and after.
    pub fn summary(&self, tm: &TempoMap) -> String {
        let (a, b) = self.range;
        let (start, end) = self.edges_ms();
        let mut s = format!(
            "bars {}-{}: {:.1} to {:.1} BPM, {} points; the playing is {:+.0} ms from the grid at the start, {:+.0} ms at the end; grid against the playing p50 {:.1} ms (was {:.1}), p90 {:.1} ms (was {:.1}), drift {:+.1} ms (was {:+.1})",
            tm.bar_of(a).0 + 1,
            tm.bar_of(b - 1e-6).0 + 1,
            self.bpm.0,
            self.bpm.1,
            self.points,
            start,
            end,
            self.after.p50,
            self.before.p50,
            self.after.p90,
            self.before.p90,
            self.after.last - self.after.first,
            self.before.last - self.before.first,
        );
        if end.abs() > 60.0 {
            s.push_str(&format!(
                "; the bar after the range takes up {end:+.0} ms (the old map is far from the playing there: check the bar count)"
            ));
        }
        s
    }

    /// How far (ms) the smoothed playing is from the old grid at the
    /// range's first and last bar line.
    pub fn edges_ms(&self) -> (f64, f64) {
        let ms = |p: Option<&Pulse>| p.map(|p| (p.fit - p.old) * 1000.0).unwrap_or(0.0);
        (ms(self.pulses.first()), ms(self.pulses.last()))
    }
}

/// TEMPO MAP FROM TRACK over beats `a..b` (widened to whole bars) of
/// `time` with the hits `on`.
pub fn analyse(
    time: &Time,
    rate: u32,
    on: &[Onset],
    a: f64,
    b: f64,
    s: &Settings,
) -> Result<Found, String> {
    let tm = TempoMap::new(time, rate);
    if tm.free {
        return Err(
            "Tempo map from track: the project is in minutes and seconds (BARS first)".into(),
        );
    }
    let (b0, b1) = bar_range(&tm, a, b);
    let pulses = follow(on, &tm, b0, b1, s.smooth_bars);
    if pulses.iter().filter(|p| p.meas.is_some()).count() < 4 {
        return Err("Tempo map from track: too few hits on the counts in the range".into());
    }
    let new = new_time(time, rate, &pulses, s.edges)?;
    let nt = TempoMap::new(&new, rate);
    let inside: Vec<&TempoPoint> = new
        .tempo
        .iter()
        .filter(|x| !time.tempo.contains(x))
        .collect();
    let (lo, hi) = inside.iter().fold((f64::MAX, f64::MIN), |(l, h), x| {
        (l.min(x.bpm), h.max(x.bpm))
    });
    Ok(Found {
        range: (b0, b1),
        before: fit_of(&pulses, &tm),
        after: fit_of(&pulses, &nt),
        points: inside.len(),
        bpm: if inside.is_empty() {
            (0.0, 0.0)
        } else {
            (lo, hi)
        },
        pulses,
        time: new,
    })
}

/// The whole job for ranges `ranges` (beats; each widened to whole bars
/// and done in turn on the map the one before left) with the guide
/// `tracks` of project `p` in `dir`: the new time and each range's
/// analysis.
pub fn run(
    dir: &Path,
    p: &Project,
    tracks: &[u32],
    ranges: &[(f64, f64)],
    s: &Settings,
    progress: &mut dyn FnMut(f32),
) -> Result<(Time, Vec<Found>), String> {
    // The project as each range left it (its audio kept in seconds).
    let mut q = p.clone();
    let mut found = Vec::new();
    let n = ranges.len().max(1) as f32;
    for (i, (a, b)) in ranges.iter().enumerate() {
        let time = q.time.clone();
        let tm = TempoMap::new(&time, p.sample_rate);
        let (b0, b1) = bar_range(&tm, *a, *b);
        // A little before and after, so a playing ahead of the grid at
        // the start (or late at the end) is heard.
        let s0 = tm.beat_to_sample(b0) - 0.25 * tm.samples_per_beat(b0) * tm.count_len(b0);
        let s1 = tm.beat_to_sample(b1) + 0.25 * tm.samples_per_beat(b1) * tm.count_len(b1);
        let on = onsets(
            dir,
            &q,
            tracks,
            s0.max(0.0) as u64,
            s1.max(0.0) as u64,
            s.sens,
            &mut |f| progress((i as f32 + f) / n),
        )?;
        let f = analyse(&time, p.sample_rate, &on, b0, b1, s)?;
        crate::retime::retime(&mut q, &f.time);
        found.push(f);
    }
    Ok((q.time, found))
}

#[cfg(test)]
pub(crate) mod tests;

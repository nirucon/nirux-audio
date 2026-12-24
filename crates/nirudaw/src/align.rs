//! 1.5.1 align: VOCAL ALIGN, TIGHTEN DOUBLES and ALIGN PHASE.
//!
//! Everything here is pure: it reads samples and gives plans, and renders
//! a plan into new samples. The dialogs (`ui/aligntools.rs`) show what a
//! plan does; the engine renders it into a new take (`ToEngine::AlignTakes`,
//! control.rs), so the original take stays one click away and APPLY is one
//! undo step.
//!
//! **Time alignment (VOCAL ALIGN, TIGHTEN DOUBLES).** Both sounds are cut
//! into 5 ms frames of 16 log band energies and a spectral flux. A
//! dynamic time warp (DTW) inside a band of +-`max_ms` finds which frame
//! of the guide each frame of the other sound belongs to. The attacks of
//! the other sound (consonants, picks) are anchors: each goes to the
//! guide's attack that DTW points at (an attack of the guide within 25 ms
//! of that point, else the point itself). The ends of phrases are anchors
//! too, so held notes stop together. STRENGTH scales every move.
//!
//! **Rendering a warp.** Around every attack (20 ms before to 50 ms after)
//! the sound is copied sample for sample, only moved: consonants and
//! picks keep their edge exactly. Between those islands the phase vocoder
//! of the clip effects (`clipfx::vocoder_map_win`, 2048-sample window,
//! identity phase locking) stretches or squeezes the vowel or the ringing
//! by what is needed, at most 0.5x to 2x; a 2 ms crossfade joins the two
//! at each edge. Where nothing moves the take is copied unchanged.
//!
//! **Phase (ALIGN PHASE).** A generalised cross-correlation (GCC with a
//! partial PHAT weighting) over up to 11 s of the clip finds the lag
//! between two tracks within +-25 ms and its sign (the polarity); the
//! peak is then refined to a fraction of a sample on the band-limited
//! correlation (golden-section search on the sum of its spectrum, which
//! is exact for sampled audio). The move is rendered with a 128-tap
//! Kaiser-windowed sinc, flat within 0.01 dB to 18 kHz at 48 kHz; a whole
//! number of samples is only a new start in the same file.
use niruaudio::dsp::fft::{Complex, Fft};
use serde::{Deserialize, Serialize};

/// Feature frames every this many milliseconds.
pub const HOP_MS: f64 = 5.0;
/// Log bands per frame.
const NB: usize = 16;
/// The farthest the warp looks (ms) for a frame's partner.
pub const MAX_MS: f64 = 150.0;
/// Around an attack the sound is moved, not stretched (ms before, after).
pub const KEEP_PRE_MS: f64 = 20.0;
pub const KEEP_POST_MS: f64 = 50.0;
/// The phase vocoder's window for the stretched stretches.
const WARP_WIN: usize = 2048;
/// The crossfade where a moved island meets a stretched stretch (ms).
const JOIN_MS: f64 = 2.0;

// ------------------------------------------------------------- features

/// The band energies of a sound every `hop` samples.
#[derive(Clone, Debug, Default)]
pub struct Bands {
    pub rate: u32,
    pub hop: usize,
    /// Per frame: 16 log band energies (dB, relative to the sound's
    /// loudest frame; at least -60).
    pub v: Vec<[f32; NB]>,
    /// Per frame: the level (dB, relative to the loudest frame).
    pub level: Vec<f32>,
    /// Per frame: the spectral flux (dB, positive part, mean over bands).
    pub flux: Vec<f32>,
}

impl Bands {
    pub fn len(&self) -> usize {
        self.v.len()
    }
    pub fn is_empty(&self) -> bool {
        self.v.is_empty()
    }
}

fn hann(n: usize) -> Vec<f32> {
    niruaudio::dsp::fft::hann(n)
}

/// The band energies of `mono` at `rate`.
pub fn bands(mono: &[f32], rate: u32) -> Bands {
    let hop = ((rate as f64 * HOP_MS / 1000.0).round() as usize).max(16);
    let win = (hop * 4).next_power_of_two();
    let w = hann(win);
    let fft = Fft::new(win);
    let n = mono.len().div_ceil(hop);
    let nyq = rate as f64 / 2.0;
    let lo = 80.0f64;
    let hi = 12000.0f64.min(nyq * 0.95);
    // Bin edges of the bands (log spaced).
    let edges: Vec<usize> = (0..=NB)
        .map(|i| {
            let f = lo * (hi / lo).powf(i as f64 / NB as f64);
            ((f / rate as f64 * win as f64).round() as usize).clamp(1, win / 2)
        })
        .collect();
    let mut buf = vec![Complex::ZERO; win];
    let mut raw: Vec<[f32; NB]> = Vec::with_capacity(n);
    let mut lev: Vec<f32> = Vec::with_capacity(n);
    for k in 0..n {
        let c = (k * hop) as i64 - (win / 2) as i64;
        for (j, b) in buf.iter_mut().enumerate() {
            let i = c + j as i64;
            let s = if i >= 0 && (i as usize) < mono.len() {
                mono[i as usize]
            } else {
                0.0
            };
            *b = Complex::new(if s.is_finite() { s } else { 0.0 } * w[j], 0.0);
        }
        fft.forward(&mut buf);
        let mut e = [0.0f32; NB];
        let mut tot = 0.0f64;
        for (bi, e) in e.iter_mut().enumerate() {
            let (a, z) = (edges[bi], edges[bi + 1].max(edges[bi] + 1));
            let p: f64 = buf[a..z.min(win / 2 + 1)]
                .iter()
                .map(|x| x.norm_sqr() as f64)
                .sum();
            tot += p;
            *e = (10.0 * (p / (z - a) as f64 + 1e-14).log10()) as f32;
        }
        raw.push(e);
        lev.push((10.0 * (tot + 1e-14).log10()) as f32);
    }
    let top_l = lev.iter().copied().fold(-300.0f32, f32::max);
    let top_b = raw
        .iter()
        .flat_map(|e| e.iter().copied())
        .fold(-300.0f32, f32::max);
    let v: Vec<[f32; NB]> = raw
        .iter()
        .map(|e| {
            let mut o = [0.0f32; NB];
            for (o, x) in o.iter_mut().zip(e) {
                *o = (x - top_b).max(-60.0);
            }
            o
        })
        .collect();
    let level: Vec<f32> = lev.iter().map(|l| (l - top_l).max(-90.0)).collect();
    let flux: Vec<f32> = (0..v.len())
        .map(|k| {
            if k == 0 {
                return 0.0;
            }
            v[k].iter()
                .zip(&v[k - 1])
                .map(|(a, b)| (a - b).max(0.0))
                .sum::<f32>()
                / NB as f32
        })
        .collect();
    Bands {
        rate,
        hop,
        v,
        level,
        flux,
    }
}

/// How unlike frame `a` of `x` and frame `b` of `y` are.
fn dist(x: &Bands, a: usize, y: &Bands, b: usize) -> f32 {
    let (p, q) = (&x.v[a], &y.v[b]);
    let d: f32 = p.iter().zip(q).map(|(u, v)| (u - v).abs()).sum::<f32>() / NB as f32;
    d / 10.0 + (x.flux[a] - y.flux[b]).abs() / 5.0
}

/// The dynamic time warp of `x` against `g` inside +-`band` frames: for
/// every frame of `x`, the frame of `g` it belongs to (the mean where a
/// frame matches several). Steps sideways cost a little more than the
/// diagonal, so the path only leaves it where the sounds really differ.
pub fn dtw(g: &Bands, x: &Bands, band: usize) -> Vec<f64> {
    let (n, m) = (x.len(), g.len());
    if n == 0 || m == 0 {
        return vec![0.0; n];
    }
    let wd = 2 * band + 1;
    let inf = f32::INFINITY;
    // Cell (i, j) is at i * wd + (j + band - i) when |i - j| <= band.
    let idx = |i: usize, j: usize| -> Option<usize> {
        let o = j as i64 - i as i64 + band as i64;
        (0..wd as i64).contains(&o).then(|| i * wd + o as usize)
    };
    let mut cost = vec![inf; n * wd];
    // 0 diagonal, 1 from (i - 1, j), 2 from (i, j - 1).
    let mut from = vec![0u8; n * wd];
    let pen = 0.15f32;
    for i in 0..n {
        let j0 = i.saturating_sub(band);
        let j1 = (i + band).min(m - 1);
        for j in j0..=j1 {
            let Some(c) = idx(i, j) else { continue };
            let d = dist(x, i, g, j);
            if i == 0 && j == 0 {
                cost[c] = d;
                continue;
            }
            let mut best = inf;
            let mut how = 0u8;
            if i > 0 && j > 0 {
                if let Some(k) = idx(i - 1, j - 1) {
                    best = cost[k];
                }
            }
            if i > 0 {
                if let Some(k) = idx(i - 1, j) {
                    if cost[k] + pen < best {
                        best = cost[k] + pen;
                        how = 1;
                    }
                }
            }
            if j > 0 {
                if let Some(k) = idx(i, j - 1) {
                    if cost[k] + pen < best {
                        best = cost[k] + pen;
                        how = 2;
                    }
                }
            }
            if best.is_finite() {
                cost[c] = best + d;
                from[c] = how;
            }
        }
    }
    // The end: the cheapest cell of the last row.
    let li = n - 1;
    let mut j = (li.saturating_sub(band)..=(li + band).min(m - 1))
        .filter_map(|j| idx(li, j).map(|c| (j, cost[c])))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0)
        .unwrap_or(li.min(m - 1));
    let mut i = li;
    let mut sum = vec![0.0f64; n];
    let mut cnt = vec![0u32; n];
    loop {
        sum[i] += j as f64;
        cnt[i] += 1;
        if i == 0 && j == 0 {
            break;
        }
        let Some(c) = idx(i, j) else { break };
        match from[c] {
            1 if i > 0 => i -= 1,
            2 if j > 0 => j -= 1,
            _ => {
                if i == 0 || j == 0 {
                    // Ran into an edge: walk along it.
                    if i > 0 {
                        i -= 1;
                    } else {
                        j -= 1;
                    }
                } else {
                    i -= 1;
                    j -= 1;
                }
            }
        }
    }
    let raw: Vec<f64> = (0..n)
        .map(|i| {
            if cnt[i] > 0 {
                sum[i] / cnt[i] as f64
            } else {
                i as f64
            }
        })
        .collect();
    // Smoothed over +-4 frames (20 ms).
    (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(4), (i + 5).min(n));
            raw[a..b].iter().sum::<f64>() / (b - a) as f64
        })
        .collect()
}

// --------------------------------------------------------------- anchors

/// A point of the other sound and where it should be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// Frame of the other sound (its clip's frame).
    pub at: u64,
    /// Frames it should move (+ later, - earlier) at full strength.
    pub d: f64,
    /// An attack (moved as an island), else the end of a phrase.
    pub onset: bool,
    /// The guide has an attack (or an end) right there; else only the
    /// warp found the place.
    pub sure: bool,
}

/// What the analysis found for one pair: the other sound's anchors
/// against the guide.
#[derive(Clone, Debug, Default)]
pub struct Matched {
    pub anchors: Vec<Anchor>,
    /// Attacks of the guide (frames of the other clip's timeline).
    pub guide_onsets: Vec<u64>,
}

/// The attacks of `mono` (frames): `groove::hits` on the flux of the
/// clip tools' analysis, at least 60 ms apart.
pub fn onsets(mono: &[f32], rate: u32) -> Vec<u64> {
    let f = crate::audiotools::analyze(&[mono.to_vec()], rate, &mut |_| {});
    let flux = crate::audiotools::transients(&f, 0.5, 60.0);
    crate::groove::hits(mono, rate, 0.5, 60.0, &flux)
}

/// The ends of phrases of `b` (frames of the sound): where the level
/// falls 30 dB below the loudest frame and stays there 80 ms.
pub fn ends(b: &Bands) -> Vec<u64> {
    let n = b.len();
    let quiet = |k: usize| b.level[k] < -30.0;
    let hold = 16usize;
    let mut out = Vec::new();
    let mut k = 1;
    while k < n {
        if quiet(k) && !quiet(k - 1) && (k..(k + hold).min(n)).all(quiet) && k + hold <= n {
            out.push((k * b.hop) as u64);
            k += hold;
        } else {
            k += 1;
        }
    }
    out
}

fn nearest(v: &[u64], x: f64, reach: f64) -> Option<u64> {
    let i = v.partition_point(|a| (*a as f64) < x);
    [i.checked_sub(1), Some(i)]
        .into_iter()
        .flatten()
        .filter_map(|k| v.get(k).copied())
        .filter(|a| (*a as f64 - x).abs() <= reach)
        .min_by(|a, b| (*a as f64 - x).abs().total_cmp(&(*b as f64 - x).abs()))
}

/// Match the other sound `x` against the guide `g` (both mono, the same
/// length, sample `i` of both at the same moment of the project).
pub fn match_sounds(g: &[f32], x: &[f32], rate: u32, max_ms: f64) -> Matched {
    let (bg, bx) = (bands(g, rate), bands(x, rate));
    if bg.is_empty() || bx.is_empty() {
        return Matched::default();
    }
    let hop = bx.hop as f64;
    let band = ((max_ms / HOP_MS).ceil() as usize).max(2);
    let path = dtw(&bg, &bx, band);
    let at_frame = |s: f64| -> f64 {
        // Where sample s of x is in g (by the warp, interpolated).
        let k = s / hop;
        let i = (k.floor() as usize).min(path.len() - 1);
        let j = (i + 1).min(path.len() - 1);
        let t = (k - i as f64).clamp(0.0, 1.0);
        (path[i] * (1.0 - t) + path[j] * t) * hop
    };
    let go = onsets(g, rate);
    let xo = onsets(x, rate);
    let ge = ends(&bg);
    let xe = ends(&bx);
    let max = max_ms * rate as f64 / 1000.0;
    let reach_on = 25.0 * rate as f64 / 1000.0;
    let reach_end = 40.0 * rate as f64 / 1000.0;
    let mut anchors = Vec::new();
    for &t in &xo {
        let e = at_frame(t as f64);
        let (to, sure) = match nearest(&go, e, reach_on) {
            Some(gx) => (gx as f64, true),
            None => (e, false),
        };
        let d = to - t as f64;
        if d.abs() <= max {
            anchors.push(Anchor {
                at: t,
                d,
                onset: true,
                sure,
            });
        }
    }
    for &t in &xe {
        let e = at_frame(t as f64);
        let (to, sure) = match nearest(&ge, e, reach_end) {
            Some(gx) => (gx as f64, true),
            None => (e, false),
        };
        let d = to - t as f64;
        if d.abs() <= max {
            anchors.push(Anchor {
                at: t,
                d,
                onset: false,
                sure,
            });
        }
    }
    anchors.sort_by_key(|a| a.at);
    drop_outliers(&mut anchors, rate);
    Matched {
        anchors,
        guide_onsets: go,
    }
}

/// An anchor the warp only guessed (not sure) whose move disagrees by
/// more than 40 ms with both neighbours, which agree with each other, is
/// a mismatch: dropped. A sure anchor (an attack on a guide attack) is
/// kept, as each syllable of a double can be off its own way.
fn drop_outliers(a: &mut Vec<Anchor>, rate: u32) {
    let lim = 40.0 * rate as f64 / 1000.0;
    if a.len() < 3 {
        return;
    }
    let keep: Vec<bool> = (0..a.len())
        .map(|i| {
            if i == 0 || i + 1 == a.len() || a[i].sure {
                return true;
            }
            let (p, c, n) = (a[i - 1].d, a[i].d, a[i + 1].d);
            !((c - p).abs() > lim && (c - n).abs() > lim && (p - n).abs() < lim)
        })
        .collect();
    let mut k = 0;
    a.retain(|_| {
        k += 1;
        keep[k - 1]
    });
}

// ------------------------------------------------------------------ plan

/// What a new take is made of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plan {
    /// A time warp: (output frame, input frame) of the clip, both rising;
    /// the take plays unchanged before the first and after the last.
    Warp { pts: Vec<(f64, f64)> },
    /// The whole take moved `delay` frames later (a fraction allowed;
    /// negative: earlier), its polarity flipped when `flip`.
    Shift { delay: f64, flip: bool },
}

impl Plan {
    /// Whether it changes nothing.
    pub fn is_none(&self) -> bool {
        match self {
            Plan::Warp { pts } => pts.iter().all(|(o, i)| (o - i).abs() < 0.5),
            Plan::Shift { delay, flip } => delay.abs() < 1e-4 && !flip,
        }
    }
}

/// The warp for `anchors` at `strength` (0..1), changing only frames
/// `range` of the clip (the moves fade to nothing at its edges). An
/// attack is an island (`KEEP_PRE_MS` before to `KEEP_POST_MS` after it)
/// that only moves; between islands the sound stretches at most 0.5x to
/// 2x, and a move that would need more is made smaller.
pub fn warp_plan(anchors: &[Anchor], strength: f64, range: (u64, u64), rate: u32) -> Plan {
    let ms = rate as f64 / 1000.0;
    let (a, b) = (range.0 as f64, range.1 as f64);
    let inside: Vec<&Anchor> = anchors
        .iter()
        .filter(|x| (x.at as f64) > a + 2.0 * ms && (x.at as f64) < b - 2.0 * ms)
        .collect();
    // Units: (first input frame, last input frame, move).
    let mut u: Vec<(f64, f64, f64)> = vec![(a, a, 0.0)];
    for (k, x) in inside.iter().enumerate() {
        let t = x.at as f64;
        let d = (x.d * strength).round();
        if x.onset {
            let prev = if k > 0 { inside[k - 1].at as f64 } else { a };
            let next = inside.get(k + 1).map(|n| n.at as f64).unwrap_or(b);
            let pre = (KEEP_PRE_MS * ms).min((t - prev) * 0.4).max(0.0);
            let post = (KEEP_POST_MS * ms).min((next - t) * 0.4).max(0.0);
            u.push(((t - pre).round(), (t + post).round(), d));
        } else {
            u.push((t.round(), t.round(), d));
        }
    }
    u.push((b, b, 0.0));
    u.sort_by(|x, y| x.0.total_cmp(&y.0));
    // Drop a unit that starts before the one before it ends.
    let mut v: Vec<(f64, f64, f64)> = Vec::with_capacity(u.len());
    for x in u {
        match v.last() {
            Some(l) if x.0 <= l.1 => {}
            _ => v.push(x),
        }
    }
    let mut u = v;
    let last = u.len() - 1;
    for _ in 0..4 {
        for i in 1..u.len() {
            let di = u[i].0 - u[i - 1].1;
            let (lo, hi) = (u[i - 1].2 - 0.5 * di, u[i - 1].2 + di);
            u[i].2 = u[i].2.clamp(lo, hi).round();
        }
        u[last].2 = 0.0;
        for i in (0..last).rev() {
            let di = u[i + 1].0 - u[i].1;
            let (lo, hi) = (u[i + 1].2 - di, u[i + 1].2 + 0.5 * di);
            u[i].2 = u[i].2.clamp(lo, hi).round();
        }
        u[0].2 = 0.0;
    }
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for (i0, i1, d) in u {
        pts.push((i0 + d, i0));
        if i1 > i0 {
            pts.push((i1 + d, i1));
        }
    }
    Plan::Warp { pts }
}

/// Where output frame `o` reads the input (frames of the clip) by `pts`.
pub fn warp_at(pts: &[(f64, f64)], o: f64) -> f64 {
    if pts.is_empty() || o <= pts[0].0 {
        let d = pts.first().map(|p| p.1 - p.0).unwrap_or(0.0);
        return o + d;
    }
    let k = pts.partition_point(|p| p.0 <= o);
    if k >= pts.len() {
        let l = pts[pts.len() - 1];
        return o + (l.1 - l.0);
    }
    let (p, q) = (pts[k - 1], pts[k]);
    let t = (o - p.0) / (q.0 - p.0).max(1e-9);
    p.1 + t * (q.1 - p.1)
}

/// The moves of `plan` at the anchors (frames, for the preview): for each
/// anchor, where it goes.
pub fn moved(pts: &[(f64, f64)], at: u64) -> f64 {
    // The inverse: output o with warp_at(o) == at.
    let x = at as f64;
    let k = pts.partition_point(|p| p.1 <= x);
    if k == 0 || k >= pts.len() {
        let d = if k == 0 {
            pts.first().map(|p| p.0 - p.1)
        } else {
            pts.last().map(|p| p.0 - p.1)
        };
        return x + d.unwrap_or(0.0);
    }
    let (p, q) = (pts[k - 1], pts[k]);
    let t = (x - p.1) / (q.1 - p.1).max(1e-9);
    p.0 + t * (q.0 - p.0)
}

/// Render the warp: `chans` hold the take from `h0` frames before the
/// clip's start; the result has the same length and the same `h0`.
pub fn render_warp(
    chans: &[Vec<f32>],
    h0: usize,
    pts: &[(f64, f64)],
    rate: u32,
    progress: &mut dyn FnMut(f32),
) -> Vec<Vec<f32>> {
    let len = chans.first().map(|c| c.len()).unwrap_or(0);
    let h = h0 as f64;
    // Segments in output frames of the buffer: (o0, o1, None) stretched,
    // (o0, o1, Some(d)) copied from o - d.
    let mut segs: Vec<(i64, i64, Option<i64>)> = Vec::new();
    let mut add = |a: i64, b: i64, d: Option<i64>| {
        if b > a {
            segs.push((a, b, d));
        }
    };
    let first = pts.first().copied().unwrap_or((0.0, 0.0));
    let last = pts.last().copied().unwrap_or((0.0, 0.0));
    add(
        0,
        (first.0 + h).round() as i64,
        Some((first.0 - first.1).round() as i64),
    );
    for w in pts.windows(2) {
        let (p, q) = (w[0], w[1]);
        let (dp, dq) = ((p.0 - p.1).round() as i64, (q.0 - q.1).round() as i64);
        let (a, b) = ((p.0 + h).round() as i64, (q.0 + h).round() as i64);
        add(a, b, (dp == dq).then_some(dp));
    }
    add(
        (last.0 + h).round() as i64,
        len as i64,
        Some((last.0 - last.1).round() as i64),
    );
    let stretched = segs.iter().any(|s| s.2.is_none());
    let mut out: Vec<Vec<f32>> = Vec::with_capacity(chans.len());
    let nch = chans.len().max(1) as f32;
    for (ci, x) in chans.iter().enumerate() {
        let src = |i: i64| -> f32 {
            if i >= 0 && (i as usize) < x.len() {
                x[i as usize]
            } else {
                0.0
            }
        };
        let mut o = vec![0.0f32; len];
        if stretched {
            let hs = (WARP_WIN / 4) as f64;
            let half = (WARP_WIN / 2) as f64;
            let map = |q: f64| warp_at(pts, q + half - h) + h - hs;
            let mut sub = |f: f32| progress((ci as f32 + f) / nch);
            o = crate::clipfx::vocoder_map_win(x, len, &map, WARP_WIN, &mut sub);
            for s in o.iter_mut() {
                if !s.is_finite() {
                    *s = 0.0;
                }
            }
        }
        let j = ((JOIN_MS * rate as f64 / 1000.0).round() as i64).max(1);
        for (si, &(a, b, d)) in segs.iter().enumerate() {
            let Some(d) = d else { continue };
            // Fades only where it meets a stretched neighbour.
            let fade_in = si > 0 && segs[si - 1].2.is_none();
            let fade_out = segs.get(si + 1).is_some_and(|s| s.2.is_none());
            let a2 = if fade_in { (a - j / 2).max(0) } else { a };
            let b2 = if fade_out {
                (b + j / 2).min(len as i64)
            } else {
                b
            };
            for k in a2..b2 {
                let v = src(k - d);
                let mut g = 1.0f32;
                if fade_in && k < a + j / 2 {
                    g = g.min(((k - a2) as f32 + 0.5) / j as f32);
                }
                if fade_out && k >= b - j / 2 {
                    g = g.min(((b2 - k) as f32 - 0.5) / j as f32);
                }
                let g = g.clamp(0.0, 1.0);
                let i = k as usize;
                o[i] = if g >= 1.0 {
                    v
                } else {
                    v * g + o[i] * (1.0 - g)
                };
            }
        }
        out.push(o);
    }
    out
}

// ----------------------------------------------------------------- phase

/// The lag between two tracks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lag {
    /// Samples the other track is later than the reference (a fraction).
    pub lag: f64,
    /// The other track's polarity is opposite.
    pub flip: bool,
    /// How clearly the correlation peaks (peak over the rms of the
    /// correlation; about 5 or less: no common sound).
    pub clarity: f32,
}

/// The lag of `x` against `r` (the same length, the same moments) within
/// +-`max` samples, or None when they share no sound.
pub fn find_lag(r: &[f32], x: &[f32], max: usize) -> Option<Lag> {
    let n = r.len().min(x.len());
    if n < 64 {
        return None;
    }
    // Up to 2^19 samples (11 s at 48 kHz) where the reference is loudest.
    let span = n.min(1 << 19);
    let start = if span < n {
        let step = (span / 8).max(1);
        let mut best = (0usize, -1.0f64);
        let mut s = 0;
        while s + span <= n {
            let e: f64 = r[s..s + span].iter().map(|v| (*v as f64).powi(2)).sum();
            if e > best.1 {
                best = (s, e);
            }
            s += step;
        }
        best.0
    } else {
        0
    };
    let m = (2 * span).next_power_of_two();
    let fft = Fft::new(m);
    let load = |v: &[f32]| -> Vec<Complex> {
        let mut b = vec![Complex::ZERO; m];
        for (i, s) in v[start..start + span].iter().enumerate() {
            b[i] = Complex::new(if s.is_finite() { *s } else { 0.0 }, 0.0);
        }
        fft.forward(&mut b);
        b
    };
    let (rf, xf) = (load(r), load(x));
    // GCC with a partial PHAT weighting (0.75): sharp, still robust.
    let g: Vec<(f64, f64)> = rf
        .iter()
        .zip(&xf)
        .map(|(a, b)| {
            let c = b.mul(a.conj());
            let (re, im) = (c.re as f64, c.im as f64);
            let mag = (re * re + im * im).sqrt();
            let w = 1.0 / (mag.powf(0.75) + 1e-20);
            (re * w, im * w)
        })
        .collect();
    let mut cc: Vec<Complex> = g
        .iter()
        .map(|(a, b)| Complex::new(*a as f32, *b as f32))
        .collect();
    fft.inverse(&mut cc);
    let max = max.min(m / 2 - 1);
    let at = |l: i64| -> f32 { cc[l.rem_euclid(m as i64) as usize].re };
    let mut best = (0i64, 0.0f32);
    for l in -(max as i64)..=(max as i64) {
        let v = at(l);
        if v.abs() > best.1.abs() {
            best = (l, v);
        }
    }
    // Clear: the peak stands out of the rest of the lag window.
    let (mut e, mut k) = (0.0f64, 0usize);
    for l in -(max as i64)..=(max as i64) {
        if (l - best.0).abs() > 3 {
            e += (at(l) as f64).powi(2);
            k += 1;
        }
    }
    let rms = (e / k.max(1) as f64).sqrt() as f32;
    let clarity = best.1.abs() / rms.max(1e-30);
    // (NaN is not clear either.)
    if clarity.is_nan() || clarity <= 8.0 {
        return None;
    }
    let sign = if best.1 < 0.0 { -1.0 } else { 1.0 };
    // The band-limited correlation at a fractional lag t.
    let eval = |t: f64| -> f64 {
        let mut s = g[0].0;
        let w = std::f64::consts::TAU * t / m as f64;
        let (c1, s1) = (w.cos(), w.sin());
        let (mut c, mut si) = (1.0f64, 0.0f64);
        for (k, gk) in g.iter().enumerate().take(m / 2).skip(1) {
            let nc = c * c1 - si * s1;
            si = si * c1 + c * s1;
            c = nc;
            if k % 4096 == 0 {
                // Keep the rotation exact over long sums.
                let a = w * k as f64;
                c = a.cos();
                si = a.sin();
            }
            s += 2.0 * (gk.0 * c - gk.1 * si);
        }
        s += g[m / 2].0 * (std::f64::consts::PI * t).cos();
        sign * s
    };
    let (mut lo, mut hi) = (best.0 as f64 - 1.0, best.0 as f64 + 1.0);
    let phi = (5f64.sqrt() - 1.0) / 2.0;
    let mut a = hi - phi * (hi - lo);
    let mut b = lo + phi * (hi - lo);
    let (mut fa, mut fb) = (eval(a), eval(b));
    for _ in 0..40 {
        if fa > fb {
            hi = b;
            b = a;
            fb = fa;
            a = hi - phi * (hi - lo);
            fa = eval(a);
        } else {
            lo = a;
            a = b;
            fa = fb;
            b = lo + phi * (hi - lo);
            fb = eval(b);
        }
    }
    let peak = (lo + hi) / 2.0;
    // x(n) = r(n - L) makes the correlation peak at L.
    Some(Lag {
        lag: peak,
        flip: sign < 0.0,
        clarity,
    })
}

fn bessel_i0(x: f64) -> f64 {
    let mut s = 1.0;
    let mut t = 1.0;
    let q = x * x / 4.0;
    for k in 1..60 {
        t *= q / (k * k) as f64;
        s += t;
        if t < 1e-17 * s {
            break;
        }
    }
    s
}

/// Half the length of the fractional delay's kernel.
const FD_HALF: i64 = 64;
const FD_BETA: f64 = 9.0;

/// `x` moved `delay` samples later (a fraction allowed), the same length:
/// out[n] = x(n - delay), band-limited (Kaiser-windowed sinc, 128 taps).
pub fn frac_delay(x: &[f32], delay: f64) -> Vec<f32> {
    let k = delay.floor();
    let f = delay - k;
    let k = k as i64;
    let n = x.len() as i64;
    if f < 1e-6 {
        return (0..n)
            .map(|i| {
                let j = i - k;
                if (0..n).contains(&j) {
                    x[j as usize]
                } else {
                    0.0
                }
            })
            .collect();
    }
    let i0b = bessel_i0(FD_BETA);
    let taps: Vec<f64> = (-FD_HALF + 1..=FD_HALF)
        .map(|j| {
            let t = j as f64 - f;
            let s = if t.abs() < 1e-12 {
                1.0
            } else {
                (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t)
            };
            let r = t / FD_HALF as f64;
            let w = if r.abs() >= 1.0 {
                0.0
            } else {
                bessel_i0(FD_BETA * (1.0 - r * r).sqrt()) / i0b
            };
            s * w
        })
        .collect();
    let sum: f64 = taps.iter().sum();
    let taps: Vec<f64> = taps.iter().map(|t| t / sum).collect();
    (0..n)
        .map(|i| {
            let mut acc = 0.0f64;
            for (ti, j) in (-FD_HALF + 1..=FD_HALF).enumerate() {
                let m = i - k - j;
                if (0..n).contains(&m) {
                    acc += x[m as usize] as f64 * taps[ti];
                }
            }
            acc as f32
        })
        .collect()
}

/// Render a shift: `chans` hold the take from `h0` frames before the
/// clip's start; the result has the same length.
pub fn render_shift(chans: &[Vec<f32>], delay: f64, flip: bool) -> Vec<Vec<f32>> {
    let s = if flip { -1.0 } else { 1.0 };
    chans
        .iter()
        .map(|c| frac_delay(c, delay).into_iter().map(|v| v * s).collect())
        .collect()
}

/// The energy of `a + b` below about 250 Hz and in all (for "why").
pub fn sum_energy(a: &[f32], b: &[f32], rate: u32) -> (f64, f64) {
    let k = (-std::f64::consts::TAU * 250.0 / rate.max(1) as f64).exp();
    let (mut y1, mut y2) = (0.0f64, 0.0f64);
    let (mut lo, mut all) = (0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b) {
        let s = (*x + *y) as f64;
        all += s * s;
        y1 = s + k * (y1 - s);
        y2 = y1 + k * (y2 - y1);
        lo += y2 * y2;
    }
    (lo, all)
}

/// The rate the align tools work at for a clip at `rate` (unchanged).
pub fn ms(frames: f64, rate: u32) -> f64 {
    frames * 1000.0 / rate.max(1) as f64
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const RATE: u32 = 48000;

    /// A deterministic noise source.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
        }
    }

    /// A sung-like syllable train: each syllable a 12 ms consonant (noise
    /// burst) then a vowel (a harmonic tone with its own pitch and
    /// vowel colour) of `lens[k]` ms, at onsets `at` (ms).
    pub(crate) fn syllables(at: &[f64], lens: &[f64], total_ms: f64, seed: u64) -> Vec<f32> {
        let n = (total_ms * RATE as f64 / 1000.0) as usize;
        let mut x = vec![0.0f32; n];
        let mut rng = Rng(seed | 1);
        for (k, (&a, &l)) in at.iter().zip(lens).enumerate() {
            let s0 = (a * RATE as f64 / 1000.0) as usize;
            let cons = (0.012 * RATE as f64) as usize;
            for i in 0..cons {
                if let Some(v) = x.get_mut(s0 + i) {
                    let env = 1.0 - i as f32 / cons as f32;
                    *v += 0.5 * env * rng.next();
                }
            }
            let f0 = 150.0 + 40.0 * ((k * 7) % 5) as f64;
            let vl = (l * RATE as f64 / 1000.0) as usize;
            for i in 0..vl {
                let t = i as f64 / RATE as f64;
                let env = (i as f64 / (0.01 * RATE as f64)).min(1.0)
                    * ((vl - i) as f64 / (0.02 * RATE as f64)).min(1.0);
                let mut v = 0.0;
                for h in 1..8 {
                    let form = if (k + h) % 3 == 0 { 1.0 } else { 0.35 };
                    v += form / h as f64 * (std::f64::consts::TAU * f0 * h as f64 * t).sin();
                }
                if let Some(o) = x.get_mut(s0 + cons + i) {
                    *o += (0.25 * env * v) as f32;
                }
            }
        }
        x
    }

    pub(crate) fn train() -> (Vec<f64>, Vec<f64>) {
        let mut at = Vec::new();
        let mut lens = Vec::new();
        let mut t = 200.0;
        for k in 0..14 {
            at.push(t);
            let l = 160.0 + 60.0 * ((k * 3) % 4) as f64;
            lens.push(l);
            t += l + 160.0 + 40.0 * (k % 3) as f64;
        }
        (at, lens)
    }

    pub(crate) fn jitter(k: usize) -> f64 {
        // +-20..60 ms, both ways.
        let j = [
            35.0, -48.0, 22.0, -27.0, 60.0, -55.0, 41.0, -20.0, 30.0, -38.0, 52.0, -44.0, 25.0,
            -33.0,
        ];
        j[k % j.len()]
    }

    #[test]
    fn a_double_is_found_and_moved_to_the_guide() {
        let (at, lens) = train();
        let total = at.last().unwrap() + 800.0;
        let g = syllables(&at, &lens, total, 7);
        let at2: Vec<f64> = at.iter().enumerate().map(|(k, a)| a + jitter(k)).collect();
        let lens2: Vec<f64> = lens
            .iter()
            .enumerate()
            .map(|(k, l)| l - 0.3 * jitter(k))
            .collect();
        let x = syllables(&at2, &lens2, total, 11);
        let m = match_sounds(&g, &x, RATE, MAX_MS);
        let on: Vec<&Anchor> = m.anchors.iter().filter(|a| a.onset).collect();
        assert_eq!(on.len(), at.len(), "{:?}", m.anchors);
        for (k, a) in on.iter().enumerate() {
            let want = (at[k] - at2[k]) * RATE as f64 / 1000.0;
            assert!(
                (a.d - want).abs() < 0.003 * RATE as f64,
                "syllable {k}: moves {:.1} ms, should {:.1} ms",
                ms(a.d, RATE),
                ms(want, RATE)
            );
        }
        // Rendered at 100 % and at 50 %: the attacks land on the guide
        // within 5 ms, and half way.
        for strength in [1.0, 0.5] {
            let n = x.len() as u64;
            let Plan::Warp { pts } = warp_plan(&m.anchors, strength, (0, n), RATE) else {
                unreachable!()
            };
            let y = render_warp(std::slice::from_ref(&x), 0, &pts, RATE, &mut |_| {});
            let yo = onsets(&y[0], RATE);
            let want: Vec<u64> = at
                .iter()
                .map(|a| (a * RATE as f64 / 1000.0) as u64)
                .collect();
            assert_eq!(
                yo.len(),
                at.len(),
                "strength {strength}: {yo:?} want {want:?} x {:?}",
                onsets(&x, RATE)
            );
            let mut worst = 0.0f64;
            for (k, o) in yo.iter().enumerate() {
                let want = at2[k] + strength * (at[k] - at2[k]);
                let got = *o as f64 * 1000.0 / RATE as f64;
                worst = worst.max((got - want).abs());
                assert!(
                    (got - want).abs() < 5.0,
                    "strength {strength} syllable {k}: at {got:.1} ms, want {want:.1} ms"
                );
            }
            eprintln!("MEASURED double at {strength}: worst attack {worst:.2} ms off its target");
        }
    }

    /// The consonants are moved, never stretched: every attack's first
    /// 40 ms is the original sample for sample.
    #[test]
    fn the_consonants_stay_sharp() {
        let (at, lens) = train();
        let total = at.last().unwrap() + 800.0;
        let g = syllables(&at, &lens, total, 7);
        let at2: Vec<f64> = at.iter().enumerate().map(|(k, a)| a + jitter(k)).collect();
        let x = syllables(&at2, &lens, total, 11);
        let m = match_sounds(&g, &x, RATE, MAX_MS);
        let Plan::Warp { pts } = warp_plan(&m.anchors, 1.0, (0, x.len() as u64), RATE) else {
            unreachable!()
        };
        let y = render_warp(std::slice::from_ref(&x), 0, &pts, RATE, &mut |_| {});
        for a in m.anchors.iter().filter(|a| a.onset) {
            let d = a.d.round() as i64;
            for i in 0..(0.040 * RATE as f64) as i64 {
                let src = a.at as i64 + i;
                let dst = src + d;
                if dst >= 0 && (dst as usize) < y[0].len() {
                    assert_eq!(y[0][dst as usize], x[src as usize], "attack at {}", a.at);
                }
            }
        }
        // No clicks: no step between samples larger than in the source.
        let step = |v: &[f32]| {
            v.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0f32, f32::max)
        };
        eprintln!(
            "MEASURED largest sample step {:.4} vs source {:.4}",
            step(&y[0]),
            step(&x)
        );
        assert!(
            step(&y[0]) <= step(&x) * 1.05,
            "{} vs {}",
            step(&y[0]),
            step(&x)
        );
    }

    #[test]
    fn nothing_to_move_copies_the_take() {
        let (at, lens) = train();
        let total = at.last().unwrap() + 500.0;
        let g = syllables(&at, &lens, total, 7);
        let m = match_sounds(&g, &g, RATE, MAX_MS);
        assert!(m.anchors.iter().all(|a| a.d.abs() < 1.0), "{:?}", m.anchors);
        let p = warp_plan(&m.anchors, 1.0, (0, g.len() as u64), RATE);
        assert!(p.is_none());
        let Plan::Warp { pts } = p else {
            unreachable!()
        };
        let y = render_warp(std::slice::from_ref(&g), 0, &pts, RATE, &mut |_| {});
        assert!(y[0] == g, "bit for bit");
    }

    pub(crate) fn noise_hits(n: usize, seed: u64) -> Vec<f32> {
        noise_hits_at(n, seed, 90.0)
    }

    fn noise_hits_at(n: usize, seed: u64, hz: f32) -> Vec<f32> {
        let mut r = Rng(seed);
        let mut x = vec![0.0f32; n];
        // Drum-like: bursts with decays, plus a low tone.
        let mut t = 1000usize;
        while t + 6000 < n {
            for i in 0..6000 {
                let e = (-(i as f32) / 900.0).exp();
                x[t + i] += 0.6 * e * r.next();
                x[t + i] += 0.4 * e * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin();
            }
            t += 9000 + (r.next().abs() * 4000.0) as usize;
        }
        x
    }

    #[test]
    fn a_lag_is_found_to_a_twentieth_of_a_sample_with_its_polarity() {
        let r = noise_hits(RATE as usize * 3, 5);
        for (lag, flip) in [(0.3, false), (12.7, true), (57.25, false), (-8.6, true)] {
            let s = if flip { -1.0 } else { 1.0 };
            let x: Vec<f32> = frac_delay(&r, lag).iter().map(|v| v * s * 0.7).collect();
            let l = find_lag(&r, &x, 1200).expect("found");
            eprintln!("MEASURED lag {lag}: {l:?}");
            assert!((l.lag - lag).abs() < 0.05, "lag {lag}: found {:.4}", l.lag);
            assert_eq!(l.flip, flip, "lag {lag}");
            // Aligned, the sum gets the low end back.
            let y: Vec<f32> = frac_delay(&x, -l.lag)
                .iter()
                .map(|v| v * if l.flip { -1.0 } else { 1.0 })
                .collect();
            let before = sum_energy(&r, &x, RATE);
            let after = sum_energy(&r, &y, RATE);
            assert!(
                after.0 > before.0 * 1.05 || lag.abs() < 1.0,
                "{lag}: {before:?} {after:?}"
            );
            assert!(after.1 >= before.1 * 0.99, "{lag}: {before:?} {after:?}");
        }
    }

    #[test]
    fn unrelated_tracks_have_no_lag() {
        let r = noise_hits(RATE as usize * 2, 5);
        let x = noise_hits_at(RATE as usize * 2, 99, 143.0);
        let x: Vec<f32> = x.iter().map(|v| v * 0.3).collect();
        // Different bursts at different places: no clear peak.
        let l = find_lag(&r, &x, 1200);
        eprintln!("MEASURED unrelated: {l:?}");
        assert_eq!(l, None);
    }

    /// The fractional delay does not colour the sound: flat within
    /// 0.1 dB to 18 kHz, and moving there and back gives the sound back.
    #[test]
    fn the_fractional_delay_is_flat_and_reversible() {
        let n = 1 << 14;
        let mut imp = vec![0.0f32; n];
        imp[n / 2] = 1.0;
        let mut most = 0.0f64;
        for f in [0.25, 0.5, 0.77] {
            let h = frac_delay(&imp, f);
            let fft = Fft::new(n);
            let mut b: Vec<Complex> = h.iter().map(|v| Complex::new(*v, 0.0)).collect();
            fft.forward(&mut b);
            let top = (18000.0 / RATE as f64 * n as f64) as usize;
            for (k, c) in b.iter().enumerate().take(top).skip(1) {
                let db = 10.0 * (c.norm_sqr() as f64).log10();
                most = most.max(db.abs());
                assert!(db.abs() < 0.1, "frac {f}: {db:.3} dB at bin {k}");
            }
        }
        // There and back on band-limited noise: the error stays far down.
        let mut r = Rng(3);
        let raw: Vec<f32> = (0..n).map(|_| r.next()).collect();
        // Band-limit to 18 kHz first (the test signal must be).
        let fft = Fft::new(n);
        let mut b: Vec<Complex> = raw.iter().map(|v| Complex::new(*v, 0.0)).collect();
        fft.forward(&mut b);
        let cut = (18000.0 / RATE as f64 * n as f64) as usize;
        for (k, c) in b.iter_mut().enumerate() {
            if k > cut && k < n - cut {
                *c = Complex::ZERO;
            }
        }
        fft.inverse(&mut b);
        let x: Vec<f32> = b.iter().map(|c| c.re).collect();
        let y = frac_delay(&frac_delay(&x, 0.37), -0.37);
        let (a, z) = (1000, n - 1000);
        let e: f64 = (a..z).map(|i| ((y[i] - x[i]) as f64).powi(2)).sum();
        let s: f64 = (a..z).map(|i| (x[i] as f64).powi(2)).sum();
        let db = 10.0 * (e / s).log10();
        eprintln!(
            "MEASURED fractional delay: within {most:.4} dB to 18 kHz; there and back {db:.1} dB"
        );
        assert!(db < -60.0, "there and back: {db:.1} dB");
    }

    #[test]
    fn a_whole_sample_shift_is_exact() {
        let r = noise_hits(20000, 5);
        let y = frac_delay(&r, 37.0);
        assert!(y[..37].iter().all(|v| *v == 0.0));
        assert_eq!(&y[37..], &r[..r.len() - 37]);
    }

    #[test]
    fn strumming_doubles_drift_and_tighten() {
        // Two guitars strumming the same eighths, the right one drifting
        // up to 30 ms late and early.
        let mut at = Vec::new();
        let mut t = 150.0;
        for _ in 0..24 {
            at.push(t);
            t += 250.0;
        }
        let lens = vec![200.0; at.len()];
        let l = syllables(&at, &lens, t + 400.0, 3);
        let drift: Vec<f64> = (0..at.len())
            .map(|k| 30.0 * ((k as f64) / 4.0).sin())
            .collect();
        let at2: Vec<f64> = at.iter().zip(&drift).map(|(a, d)| a + d).collect();
        let r = syllables(&at2, &lens, t + 400.0, 4);
        let m = match_sounds(&l, &r, RATE, MAX_MS);
        let on: Vec<&Anchor> = m.anchors.iter().filter(|a| a.onset).collect();
        assert_eq!(on.len(), at.len());
        let worst = on.iter().map(|a| ms(a.d.abs(), RATE)).fold(0.0, f64::max);
        assert!(worst > 25.0, "the drift shows: {worst:.1} ms");
        let Plan::Warp { pts } = warp_plan(&m.anchors, 1.0, (0, r.len() as u64), RATE) else {
            unreachable!()
        };
        let y = render_warp(std::slice::from_ref(&r), 0, &pts, RATE, &mut |_| {});
        let yo = onsets(&y[0], RATE);
        let after = yo
            .iter()
            .zip(&at)
            .map(|(o, a)| (ms(*o as f64, RATE) - a).abs())
            .fold(0.0, f64::max);
        eprintln!("MEASURED strums: drift up to {worst:.1} ms, after {after:.2} ms");
        for (k, o) in yo.iter().enumerate() {
            let got = ms(*o as f64, RATE);
            assert!(
                (got - at[k]).abs() < 3.0,
                "strum {k}: {got:.1} vs {:.1}",
                at[k]
            );
        }
    }
}

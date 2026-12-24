//! 1.5.0 groove: QUANTIZE AUDIO (attacks moved to the grid, the same for
//! every track of an edit group) and TEMPO FROM PLAYING (a tempo map
//! built from a performance recorded without a click).
//!
//! Everything here is pure: it works on the analysis of `audiotools`
//! (feature frames every 5 ms) and the mono sound, and gives slices,
//! beats and Ops. The dialogs (`ui/cliptools.rs`) preview the result of
//! every setting at once and send one `Op::Batch` (one undo step).
//!
//! **Slices and gaps.** A hit is cut a little before its attack (on a
//! zero crossing). Hit k moves by `d[k]` frames. Where two neighbours
//! move apart, the later one is filled backwards from the tail of the
//! hit before it (it starts earlier in its file), so no attack is ever
//! played twice and nothing goes silent; where they move together, the
//! earlier one ends sooner. Each join is a short crossfade placed wholly
//! before the later attack, so the attack itself is never faded. Only
//! when a hit moves so far that the fill would reach back into the
//! attack before it, a short silence is left (with fades).
use crate::audiotools::Feat;
use crate::model::{Clip, ClipData, Project, TempoPoint, Time};
use crate::ops::Op;
use crate::tempo::TempoMap;

// ------------------------------------------------------------- attacks

/// The attack of a hit near `at` (a sample): within `reach` before it to
/// twice `reach` after it (the flux of `audiotools` rises early), the
/// first sample whose level reaches 30 % of the loudest one there, when
/// that is clearly louder (6 dB) than the 20 ms before the window. `at`
/// when nothing stands out.
pub fn attack(mono: &[f32], at: u64, reach: usize) -> u64 {
    let n = mono.len();
    if n == 0 {
        return at;
    }
    let a = (at as usize).saturating_sub(reach).min(n - 1);
    let b = (at as usize + 2 * reach).min(n);
    if b <= a + 1 {
        return at;
    }
    let (pk_i, peak) = mono[a..b]
        .iter()
        .enumerate()
        .fold(
            (0, 0.0f32),
            |m, (i, x)| if x.abs() > m.1 { (i, x.abs()) } else { m },
        );
    if peak <= 1e-6 {
        return at;
    }
    let th = 0.3 * peak;
    // Back from the peak to where the sound was quiet: the attack is the
    // first loud sample after it (a decay before the window stays out).
    let ms = (reach / 10).max(8);
    let mut i = a + pk_i;
    while i > a {
        let lo = i.saturating_sub(ms).max(a);
        if mono[lo..i].iter().fold(0.0f32, |m, x| m.max(x.abs())) < th {
            break;
        }
        i = lo;
    }
    let pre_a = i.saturating_sub(reach * 2);
    let before = mono[pre_a..i.max(pre_a)]
        .iter()
        .fold(0.0f32, |m, x| m.max(x.abs()));
    if before * 2.0 > peak {
        return at;
    }
    (i..b)
        .find(|k| mono[*k].abs() >= th)
        .map(|k| k as u64)
        .unwrap_or(at)
}

/// The hits of `x` at `rate` (attack samples, in order, at least
/// `gap_ms` apart): where the level jumps (12 dB over the 20 ms before
/// it at SENSITIVITY 0.5; 6 dB at 1, 18 dB at 0) and the onsets the
/// spectral flux finds over a ringing sound (`flux`, from
/// `audiotools::transients`), each set on its first loud sample.
pub fn hits(x: &[f32], rate: u32, sens: f32, gap_ms: f32, flux: &[u64]) -> Vec<u64> {
    let ms = (rate as usize / 1000).max(1);
    let nb = x.len() / ms;
    if nb < 2 {
        return Vec::new();
    }
    let env: Vec<f32> = (0..nb)
        .map(|j| {
            x[j * ms..(j + 1) * ms]
                .iter()
                .fold(0.0f32, |m, v| m.max(v.abs()))
        })
        .collect();
    let top = env.iter().copied().fold(0.0f32, f32::max);
    if top <= 1e-6 {
        return Vec::new();
    }
    let sens = sens.clamp(0.0, 1.0);
    let floor = top * 10f32.powf(-(20.0 + 30.0 * sens) / 20.0);
    let ratio = 10f32.powf((18.0 - 12.0 * sens) / 20.0);
    let mut cand: Vec<u64> = Vec::new();
    let mut j = 1;
    while j < nb {
        let before = env[j.saturating_sub(20)..j]
            .iter()
            .copied()
            .fold(0.0f32, f32::max);
        let after = env[j..(j + 5).min(nb)]
            .iter()
            .copied()
            .fold(0.0f32, f32::max);
        if after >= floor && after >= before * ratio && env[j] > before {
            let th = 0.3 * after;
            let end = ((j + 6) * ms).min(x.len());
            if let Some(k) = (j * ms..end).find(|k| x[*k].abs() >= th) {
                cand.push(k as u64);
            }
            j += 5;
        } else {
            j += 1;
        }
    }
    for f in flux {
        let a = attack(x, *f, ms * 10);
        let k = (a as usize / ms).min(nb - 1);
        let before = env[k.saturating_sub(20)..k]
            .iter()
            .copied()
            .fold(0.0f32, f32::max);
        let after = env[k..(k + 10).min(nb)]
            .iter()
            .copied()
            .fold(0.0f32, f32::max);
        if after >= floor && after >= before * 2.0 {
            cand.push(a);
        }
    }
    cand.sort_unstable();
    let gap = (gap_ms.max(1.0) as f64 * rate as f64 / 1000.0) as u64;
    let mut out: Vec<u64> = Vec::new();
    for c in cand {
        match out.last() {
            Some(l) if c < l + gap => {}
            _ => out.push(c),
        }
    }
    out
}

/// A zero crossing at or before `at` within `reach` samples (else `at`).
pub fn zero_before(x: &[f32], at: usize, reach: usize) -> usize {
    if x.is_empty() {
        return at;
    }
    let at = at.min(x.len() - 1);
    for i in (at.saturating_sub(reach)..=at).rev() {
        if i == 0 {
            return 0;
        }
        if (x[i - 1] <= 0.0) != (x[i] <= 0.0) {
            return i;
        }
    }
    at
}

// ------------------------------------------------------------ quantize

/// QUANTIZE AUDIO's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quant {
    /// The grid (beats).
    pub grid: f64,
    /// 0..1: how far a hit goes toward its grid line.
    pub strength: f64,
    /// 0..1: the grid's off-beats come later (1: a triplet feel).
    pub swing: f64,
    /// 0..1 of half a grid step: hits further from a line stay (1: all
    /// move).
    pub window: f64,
    /// The crossfade at each join (frames).
    pub xf: u64,
}

impl Default for Quant {
    fn default() -> Self {
        Quant {
            grid: 0.25,
            strength: 1.0,
            swing: 0.0,
            window: 1.0,
            xf: 192,
        }
    }
}

/// The grids QUANTIZE AUDIO offers: (name, beats).
pub const GRIDS: [(&str, f64); 6] = [
    ("1/4", 1.0),
    ("1/8", 0.5),
    ("1/16", 0.25),
    ("1/32", 0.125),
    ("1/8 T", 1.0 / 3.0),
    ("1/16 T", 1.0 / 6.0),
];

/// The grid line (beats) a hit at `beat` goes to, swing applied.
pub fn grid_line(beat: f64, q: &Quant) -> f64 {
    let g = q.grid.max(1e-6);
    // Swing delays every second line by up to a third of a step.
    let late = g * q.swing.clamp(0.0, 1.0) / 3.0;
    let k = (beat / g).floor();
    let mut best = (f64::MAX, beat);
    for j in [k - 1.0, k, k + 1.0, k + 2.0] {
        let mut line = j * g;
        if (j as i64).rem_euclid(2) == 1 {
            line += late;
        }
        let d = (line - beat).abs();
        if d < best.0 {
            best = (d, line);
        }
    }
    best.1
}

/// Where each attack goes: the move in frames (+ later). `attacks` are
/// frames of a clip starting at sample `s0`.
pub fn moves(attacks: &[u64], s0: f64, tm: &TempoMap, q: &Quant) -> Vec<i64> {
    attacks
        .iter()
        .map(|a| {
            let at = s0 + *a as f64;
            let beat = tm.sample_to_beat(at);
            let line = grid_line(beat, q);
            let half = tm.samples_per_beat(beat) * q.grid * 0.5;
            let d = tm.beat_to_sample(line) - at;
            if d.abs() > half * q.window.clamp(0.0, 1.0) + 0.5 {
                0
            } else {
                (d * q.strength.clamp(0.0, 1.0)).round() as i64
            }
        })
        .collect()
}

/// One piece of the quantized clip: frames `src.0..src.1` of the clip as
/// it was, played from frame `at` of it (may be before 0 for the first
/// hit only when the clip has room), with fades.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slice {
    pub src: (u64, u64),
    pub at: i64,
    pub fade_in: u64,
    pub fade_out: u64,
}

impl Slice {
    pub fn len(&self) -> u64 {
        self.src.1.saturating_sub(self.src.0)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn end(&self) -> i64 {
        self.at + self.len() as i64
    }
}

/// The slices of a clip `frames` long with hits whose attacks are
/// `attacks` (frames, in order) cut at `cuts` (a little before each
/// attack), each moved by `d` (`moves`). The part before the first hit
/// stays. Moves that would put two joins closer than a crossfade are
/// made the same (the hits move together).
pub fn slices(frames: u64, attacks: &[u64], cuts: &[u64], d: &[i64], xf: u64) -> Vec<Slice> {
    let n = attacks.len().min(cuts.len()).min(d.len());
    let xf = xf.max(1);
    // Moves and joins (output frames), in order, never crossing.
    let mut dd: Vec<i64> = Vec::with_capacity(n + 1);
    let mut b: Vec<i64> = Vec::with_capacity(n + 1);
    let mut s: Vec<i64> = Vec::with_capacity(n + 1);
    let mut e: Vec<i64> = vec![0; n + 1];
    dd.push(0);
    b.push(0);
    s.push(0);
    let guard = (xf as i64 * 3).max(240);
    for k in 1..=n {
        let c = cuts[k - 1].min(frames) as i64;
        let a = attacks[k - 1] as i64;
        let mut dk = d[k - 1];
        // Not into the clip's start, not before the previous join.
        loop {
            let prev = dd[k - 1];
            let bk = c + prev.min(dk);
            if (bk > b[k - 1] + 2 * xf as i64 && bk > xf as i64) || dk == prev {
                break;
            }
            dk = prev;
        }
        let prev = dd[k - 1];
        let mut bk = c + prev.min(dk);
        let mut sk = bk - dk;
        // The fill reaches back no further than just after the attack
        // before (none for the part before the first hit).
        let lo = if k >= 2 {
            attacks[k - 2] as i64 + guard
        } else {
            0
        }
        .min(c);
        if sk - (xf as i64) < lo {
            sk = lo + xf as i64;
            bk = sk + dk;
        }
        // The one before ends at the join, never into this attack.
        let ek = (bk - prev).min(a);
        e[k - 1] = ek;
        dd.push(dk);
        b.push(bk);
        s.push(sk);
    }
    // The last one ends with the clip (never reading past its end).
    let last = dd[n];
    e[n] = (frames as i64 + last.min(0)) - last;
    let mut out = Vec::with_capacity(n + 1);
    for k in 0..=n {
        let (s0, lead) = if k == 0 {
            (0, 0)
        } else {
            let lead = (xf as i64).min(s[k]);
            (s[k] - lead, lead as u64)
        };
        let e0 = e[k].clamp(s0, frames as i64);
        if e0 <= s0 {
            continue;
        }
        let at = s0 + dd[k];
        // A gap after it: fade out; else the next one's lead overlaps.
        let fade_out = if k < n { xf } else { 0 };
        out.push(Slice {
            src: (s0 as u64, e0 as u64),
            at,
            fade_in: lead,
            fade_out: fade_out.min((e0 - s0) as u64 / 2),
        });
    }
    out
}

/// One undo step: clip `c` on track `track` (starting at sample `s0`)
/// replaced by its slices. Audio clips only (looped ones are refused).
/// The group expands it to every grouped track with the same frames.
pub fn quantize_ops(track: u32, c: &Clip, sl: &[Slice], tm: &TempoMap) -> Option<Op> {
    let ClipData::Audio {
        frames,
        fade_in: fi0,
        fade_out: fo0,
        looped,
        ..
    } = &c.data
    else {
        return None;
    };
    if looped.is_some() || sl.is_empty() {
        return None;
    }
    let frames = *frames;
    let s0 = tm.beat_to_sample(c.start);
    let mut ops = vec![Op::RemoveClips { ids: vec![c.id] }];
    for (i, x) in sl.iter().enumerate() {
        let (a, b) = x.src;
        if b <= a {
            continue;
        }
        let mut n = c.clone();
        if a > 0 {
            let at = tm.sample_to_beat(s0 + a as f64);
            n = crate::ops::split_clip(&n, at, 0, tm).1;
        }
        if b < frames {
            let at = tm.sample_to_beat(s0 + b as f64);
            n = crate::ops::split_clip(&n, at, 0, tm).0;
        }
        n.id = 0;
        n.start = tm.sample_to_beat(s0 + x.at as f64).max(0.0);
        if let ClipData::Audio {
            frames: nf,
            fade_in,
            fade_out,
            ext,
            ..
        } = &mut n.data
        {
            *fade_in = if i == 0 { *fi0 } else { x.fade_in }.min(*nf / 2);
            *fade_out = if b >= frames { *fo0 } else { x.fade_out }.min(*nf / 2);
            // The joins are the slices' own fades: no automatic
            // crossfade on top of them.
            if i > 0 {
                ext.xfade = Some(0);
            }
        }
        ops.push(Op::AddClip { track, clip: n });
    }
    Some(Op::Batch { ops })
}

// ------------------------------------------------- tempo from playing

/// The onset strength of feature frames: the flux over its local mean,
/// positive part, scaled to unit spread.
fn onset_env(f: &Feat) -> Vec<f32> {
    let n = f.len();
    if n == 0 {
        return Vec::new();
    }
    let w = 40usize; // 200 ms each side
    let mut pre = vec![0.0f64; n + 1];
    for k in 0..n {
        pre[k + 1] = pre[k] + f.flux[k] as f64;
    }
    let mut o: Vec<f32> = (0..n)
        .map(|k| {
            let (a, b) = (k.saturating_sub(w), (k + w + 1).min(n));
            let m = (pre[b] - pre[a]) / (b - a) as f64;
            (f.flux[k] as f64 - m).max(0.0) as f32
        })
        .collect();
    let sd = (o.iter().map(|x| x * x).sum::<f32>() / n as f32).sqrt();
    if sd > 1e-9 {
        for x in o.iter_mut() {
            *x /= sd;
        }
    }
    o
}

/// The autocorrelation peak of `o[a..b]` in lags `lo..=hi` weighted by
/// `weight(lag)`: (lag in frames, refined, and its score).
fn period(
    o: &[f32],
    a: usize,
    b: usize,
    lo: usize,
    hi: usize,
    weight: &dyn Fn(f64) -> f64,
) -> Option<(f64, f64)> {
    if b <= a + hi + 2 || lo < 2 || hi <= lo {
        return None;
    }
    let ac: Vec<f64> = (lo - 1..=hi + 1)
        .map(|lag| {
            let mut s = 0.0f64;
            for k in a..b - lag {
                s += o[k] as f64 * o[k + lag] as f64;
            }
            s / (b - a - lag) as f64
        })
        .collect();
    let mut best: Option<(usize, f64)> = None;
    for i in 1..ac.len() - 1 {
        if ac[i] < ac[i - 1] || ac[i] < ac[i + 1] {
            continue;
        }
        let lag = (lo - 1 + i) as f64;
        let v = ac[i] * weight(lag);
        if best.is_none_or(|x| v > x.1) {
            best = Some((i, v));
        }
    }
    let (i, v) = best?;
    let (y0, y1, y2) = (ac[i - 1], ac[i], ac[i + 1]);
    let den = y0 - 2.0 * y1 + y2;
    let off = if den.abs() > 1e-12 {
        (0.5 * (y0 - y2) / den).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some(((lo - 1 + i) as f64 + off, v))
}

/// Beats found in a performance: sample positions (frames of the clip)
/// and the tempo they start at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beats {
    pub at: Vec<u64>,
    pub bpm: f64,
}

/// Track the beats of a performance (`f` its analysis, `mono` its sound)
/// near `prior` BPM (None: anything from 50 to 220, about 120 likely).
/// The tempo may drift and jump; each beat is set on the attack nearest
/// to it.
pub fn track_beats(f: &Feat, mono: &[f32], prior: Option<f64>) -> Beats {
    let o = onset_env(f);
    let n = o.len();
    let fps = 1.0 / crate::audiotools::HOP_S;
    if n < (fps * 2.0) as usize {
        return Beats::default();
    }
    let bpm_of = |lag: f64| 60.0 * fps / lag;
    let (lo_bpm, hi_bpm) = match prior {
        Some(p) => ((p / 1.45).max(20.0), (p * 1.45).min(400.0)),
        None => (50.0, 220.0),
    };
    let lo = (60.0 * fps / hi_bpm).floor().max(3.0) as usize;
    let hi = (60.0 * fps / lo_bpm).ceil() as usize;
    let centre = prior.unwrap_or(120.0);
    let sigma = if prior.is_some() { 0.25 } else { 0.9 };
    let w_global = |lag: f64| {
        let x = (bpm_of(lag) / centre).log2() / sigma;
        (-0.5 * x * x).exp()
    };
    let Some((pg, _)) = period(&o, 0, n, lo, hi, &w_global) else {
        return Beats::default();
    };
    // The local period: 4 s windows every 0.5 s, near the global one
    // (tempo changes up to about a third either way follow).
    let win = (4.0 * fps) as usize;
    let step = (0.5 * fps) as usize;
    let mut local: Vec<(usize, f64)> = Vec::new();
    let llo = ((pg / 1.4).floor() as usize).max(3);
    let lhi = (pg * 1.4).ceil() as usize;
    let w_local = |lag: f64| {
        let x = (lag / pg).ln() / 0.35;
        (-0.5 * x * x).exp()
    };
    let mut k = 0;
    while k + win / 2 < n {
        let (a, b) = (k.saturating_sub(win / 2), (k + win / 2).min(n));
        if let Some((p, _)) = period(&o, a, b, llo, lhi, &w_local) {
            local.push((k, p));
        }
        k += step;
    }
    // Median of three against single stray windows.
    let smooth: Vec<(usize, f64)> = (0..local.len())
        .map(|i| {
            let mut v: Vec<f64> = local[i.saturating_sub(1)..(i + 2).min(local.len())]
                .iter()
                .map(|x| x.1)
                .collect();
            v.sort_by(|a, b| a.total_cmp(b));
            (local[i].0, v[v.len() / 2])
        })
        .collect();
    let per = |k: usize| -> f64 {
        if smooth.is_empty() {
            return pg;
        }
        let i = smooth.partition_point(|x| x.0 <= k);
        if i == 0 {
            return smooth[0].1;
        }
        if i >= smooth.len() {
            return smooth[smooth.len() - 1].1;
        }
        let (a, b) = (smooth[i - 1], smooth[i]);
        let t = (k - a.0) as f64 / (b.0 - a.0).max(1) as f64;
        a.1 + (b.1 - a.1) * t
    };
    // Dynamic programming (Ellis 2007) with the local period.
    let alpha = 80.0;
    let mut score = vec![0.0f64; n];
    let mut back = vec![usize::MAX; n];
    for k in 0..n {
        let p = per(k);
        let (a, b) = ((p * 0.5).round() as usize, (p * 2.0).round() as usize);
        let mut best = (0.0f64, usize::MAX);
        if k > a {
            for tau in a.max(1)..=b.min(k) {
                let j = k - tau;
                let pen = (tau as f64 / p).ln();
                let v = score[j] - alpha * pen * pen;
                if best.1 == usize::MAX || v > best.0 {
                    best = (v, j);
                }
            }
        }
        // A chain may start anywhere (the first beat has nothing before
        // it to be penalised against).
        if best.1 != usize::MAX && best.0 > 0.0 {
            score[k] = o[k] as f64 + best.0;
            back[k] = best.1;
        } else {
            score[k] = o[k] as f64;
        }
    }
    // The end: the best score within the last period.
    let tail = (pg.ceil() as usize).min(n);
    let mut k = (n - tail..n)
        .max_by(|a, b| score[*a].total_cmp(&score[*b]))
        .unwrap_or(n - 1);
    let mut frames = vec![k];
    while back[k] != usize::MAX {
        k = back[k];
        frames.push(k);
    }
    frames.reverse();
    // Before the first onset nobody played: drop beats in silence at the
    // ends (no onset near them).
    let strong = |k: usize| {
        let (a, b) = (k.saturating_sub(3), (k + 4).min(n));
        o[a..b].iter().copied().fold(0.0, f32::max) > 0.5
    };
    while frames.first().is_some_and(|k| !strong(*k)) {
        frames.remove(0);
    }
    while frames.last().is_some_and(|k| !strong(*k)) {
        frames.pop();
    }
    let reach = (f.rate as f64 * 0.015) as usize;
    let at: Vec<u64> = frames
        .iter()
        .map(|k| {
            // The flux frame sits about half a window after the attack.
            let s = f.sample(k.saturating_sub(1));
            attack(mono, s + f.hop as u64 / 2, reach)
        })
        .collect();
    let bpm = if at.len() >= 2 {
        let span = (at[at.len().min(9) - 1] - at[0]) as f64 / f.rate as f64;
        60.0 * (at.len().min(9) - 1) as f64 / span.max(1e-6)
    } else {
        bpm_of(pg)
    };
    Beats { at, bpm }
}

/// Double time: a beat between each two.
pub fn double(at: &[u64]) -> Vec<u64> {
    let mut v = Vec::with_capacity(at.len() * 2);
    for w in at.windows(2) {
        v.push(w[0]);
        v.push(w[0] + (w[1] - w[0]) / 2);
    }
    v.extend(at.last());
    v
}

/// Half time: every second beat (from `from`).
pub fn half(at: &[u64], from: usize) -> Vec<u64> {
    at.iter().skip(from % 2).step_by(2).copied().collect()
}

/// A tempo map found from a performance.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    pub tempo: Vec<TempoPoint>,
    /// Seconds everything moves later so whole bars at the first tempo
    /// fit before the first beat (0: nothing moves).
    pub shift: f64,
}

/// The tempo map that puts beat `i` of `times` (seconds from the
/// project's start, in order) on a count of the meter, with count
/// `downbeat` (0-based) on a bar line. `counts` per bar, `q` quarter
/// notes per count (1 in 4/4, 0.5 in 6/8). `smooth` 0..1 averages the
/// beat lengths over up to 8 beats; points are set only where the tempo
/// would else drift more than `tol` seconds from a beat. Before the first
/// beat whole counts lead in at a tempo within 20 % of the first one;
/// when the time before it is too short for that, everything moves later
/// (`Map::shift`) and the lead-in plays at the first tempo.
pub fn tempo_points(
    times: &[f64],
    counts: u32,
    q: f64,
    downbeat: usize,
    smooth: f64,
    tol: f64,
) -> Map {
    if times.len() < 2 {
        return Map::default();
    }
    let counts = counts.max(1) as usize;
    let mut dt: Vec<f64> = times.windows(2).map(|w| (w[1] - w[0]).max(1e-4)).collect();
    let k = (smooth.clamp(0.0, 1.0) * 8.0).round() as usize;
    if k > 0 {
        let raw = dt.clone();
        for (i, v) in dt.iter_mut().enumerate() {
            let (a, b) = (i.saturating_sub(k), (i + k + 1).min(raw.len()));
            *v = raw[a..b].iter().sum::<f64>() / (b - a) as f64;
        }
    }
    // The beats' times after smoothing, from the first one.
    let mut t = vec![times[0]];
    for d in &dt {
        t.push(t.last().unwrap() + d);
    }
    let bpm1 = 60.0 * q / dt[0];
    // Counts before the first beat: downbeat lands on a bar line.
    let r = (counts - downbeat % counts) % counts;
    let t0 = t[0];
    let mut best: Option<(f64, usize)> = None;
    let mut n = r;
    while n <= r + counts * 64 && t0 > 1e-3 {
        if n > 0 {
            let bpm = 60.0 * q * n as f64 / t0;
            let d = (bpm / bpm1).ln().abs();
            if (10.0..=400.0).contains(&bpm) && best.is_none_or(|b| d < b.0) {
                best = Some((d, n));
            }
        }
        n += counts;
    }
    let (lead, shift) = match best {
        _ if t0 <= 1e-3 && r == 0 => (0, 0.0),
        Some((d, n)) if d <= 1.2f64.ln() => (n, 0.0),
        _ => {
            // Whole counts at the first tempo, the music later.
            let beat_s = 60.0 * q / bpm1;
            let mut n = if r == 0 { counts } else { r };
            while (n as f64) * beat_s < t0 - 1e-9 {
                n += counts;
            }
            (n, n as f64 * beat_s - t0)
        }
    };
    for x in t.iter_mut() {
        *x += shift;
    }
    let mut pts = Vec::new();
    if lead > 0 {
        pts.push(TempoPoint {
            beat: 0.0,
            bpm: (60.0 * q * lead as f64 / t[0].max(1e-6)).clamp(10.0, 400.0),
            ramp: false,
        });
    }
    // Greedy: one tempo as long as it keeps every beat within `tol`.
    let mut p = 0;
    while p + 1 < t.len() {
        let mut j = p + 1;
        while j + 1 < t.len() {
            let cand = j + 1;
            let bpm = 60.0 * q * (cand - p) as f64 / (t[cand] - t[p]);
            let ok = (p + 1..cand).all(|i| {
                let pred = t[p] + (i - p) as f64 * 60.0 * q / bpm;
                (pred - t[i]).abs() <= tol
            });
            if !ok {
                break;
            }
            j = cand;
        }
        let bpm = 60.0 * q * (j - p) as f64 / (t[j] - t[p]);
        pts.push(TempoPoint {
            beat: (lead + p) as f64 * q,
            bpm: bpm.clamp(10.0, 400.0),
            ramp: false,
        });
        p = j;
    }
    if pts.is_empty() {
        pts.push(TempoPoint {
            beat: 0.0,
            bpm: bpm1.clamp(10.0, 400.0),
            ramp: false,
        });
    }
    if pts[0].beat > 0.0 {
        let b = pts[0].bpm;
        pts.insert(
            0,
            TempoPoint {
                beat: 0.0,
                bpm: b,
                ramp: false,
            },
        );
    }
    // Neighbours with the same tempo are one.
    pts.dedup_by(|b, a| (a.bpm - b.bpm).abs() < 1e-9);
    Map { tempo: pts, shift }
}

/// Ops that lay the time map `new` under the project and keep every clip
/// (audio and MIDI, notes and controllers), automation point, marker and
/// lyric where it sounds now (its seconds, plus `shift` seconds for all
/// of them). Parts, songs, the loop and the punch stay on their bars.
/// Then `Op::SetTime`.
pub fn keep_time_ops(p: &Project, new: &Time, shift: f64) -> Vec<Op> {
    let ot = TempoMap::new(&p.time, p.sample_rate);
    let nt = TempoMap::new(new, p.sample_rate);
    let by = shift * p.sample_rate as f64;
    let mut ops = keep_time_with(p, |b: f64| nt.sample_to_beat(ot.beat_to_sample(b) + by));
    ops.push(Op::SetTime { time: new.clone() });
    ops
}

/// The clip, automation, marker and lyric ops of [`keep_time_ops`] with
/// `conv` taking an old beat to its new one (no `Op::SetTime`).
pub fn keep_time_with(p: &Project, conv: impl Fn(f64) -> f64) -> Vec<Op> {
    let mut ops = Vec::new();
    for t in &p.tracks {
        for c in &t.clips {
            let mut n = (**c).clone();
            n.start = conv(c.start).max(0.0);
            let (s_old, s_new) = (c.start, n.start);
            let rel = |x: f64| conv(s_old + x) - s_new;
            if let ClipData::Midi { len, takes, looped } = &mut n.data {
                *len = rel(*len).max(1e-3);
                if let Some(l) = looped.as_mut() {
                    *l = rel(*l).max(1e-3);
                }
                for tk in takes.iter_mut() {
                    for note in tk.notes.iter_mut() {
                        let (a, e) = (note.0, note.0 + note.1);
                        note.0 = rel(a).max(0.0);
                        note.1 = (rel(e) - note.0).max(1e-4);
                    }
                    for l in tk.cc.iter_mut() {
                        for pt in l.points.iter_mut() {
                            pt.0 = rel(pt.0).max(0.0);
                        }
                    }
                }
                for s in n.comp.iter_mut() {
                    s.0 = rel(s.0).max(0.0);
                }
            }
            if n != **c {
                ops.push(Op::SetClip { clip: n });
            }
        }
        for l in &t.automation {
            let mut m = l.clone();
            for pt in m.points.iter_mut() {
                pt.0 = conv(pt.0).max(0.0);
            }
            if m != *l {
                ops.push(Op::SetLane {
                    track: t.id,
                    lane: m,
                });
            }
        }
    }
    if !p.markers.is_empty() {
        let mut m = p.markers.clone();
        for x in m.iter_mut() {
            x.beat = conv(x.beat).max(0.0);
        }
        if m != p.markers {
            ops.push(Op::SetMarkers { markers: m });
        }
    }
    if !p.lyrics.is_empty() {
        let mut m = p.lyrics.clone();
        for x in m.iter_mut() {
            let was = x.beat;
            x.beat = conv(was).max(0.0);
            // 1.5.2 integ: synced words (beats from the line) stay where
            // they sound too.
            for w in x.words.iter_mut() {
                *w = (conv(was + *w) - x.beat).max(0.0);
            }
        }
        if m != p.lyrics {
            ops.push(Op::SetLyrics { lyrics: m });
        }
    }
    ops
}

/// The beats' times after smoothing (`smooth` 0..1 averages the beat
/// lengths over up to 8 beats), from the first one.
pub fn smoothed(times: &[f64], smooth: f64) -> Vec<f64> {
    if times.len() < 2 {
        return times.to_vec();
    }
    let mut dt: Vec<f64> = times.windows(2).map(|w| (w[1] - w[0]).max(1e-4)).collect();
    let k = (smooth.clamp(0.0, 1.0) * 8.0).round() as usize;
    if k > 0 {
        let raw = dt.clone();
        for (i, v) in dt.iter_mut().enumerate() {
            let (a, b) = (i.saturating_sub(k), (i + k + 1).min(raw.len()));
            *v = raw[a..b].iter().sum::<f64>() / (b - a) as f64;
        }
    }
    let mut t = vec![times[0]];
    for d in &dt {
        t.push(t.last().unwrap() + d);
    }
    t
}

/// The sound of slices `sl` (frames of the clip) laid out from mono
/// sound `x` that starts at clip frame `off` (as long as `x`), with
/// linear fades: QUANTIZE AUDIO's PREVIEW (1.5.1), close to what the
/// engine plays once applied.
pub fn render_slices(x: &[f32], off: u64, sl: &[Slice]) -> Vec<f32> {
    let n = x.len();
    let mut out = vec![0.0f32; n];
    for s in sl {
        let len = s.len() as usize;
        for i in 0..len {
            let o = s.at + i as i64 - off as i64;
            let src = (s.src.0 + i as u64).checked_sub(off);
            let (Ok(o), Some(src)) = (usize::try_from(o), src) else {
                continue;
            };
            if o >= n || src as usize >= n {
                continue;
            }
            let mut g = 1.0;
            if (i as u64) < s.fade_in {
                g *= i as f32 / s.fade_in as f32;
            }
            let left = (len - i) as u64;
            if left <= s.fade_out {
                g *= (left - 1) as f32 / s.fade_out.max(1) as f32;
            }
            out[o] += g * x[src as usize];
        }
    }
    out
}

pub mod span;

#[cfg(test)]
mod tests;

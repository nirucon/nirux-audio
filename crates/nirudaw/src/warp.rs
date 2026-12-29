//! 1.10.0 warp: QUANTIZE AUDIO for drums, bass and guitar, and warp
//! markers (a hit dragged in Edit).
//!
//! **The model.** A warp is a new take rendered from the take as
//! recorded (`Warp::base`) and described by its markers: where each hit
//! is in the recording and where it plays. The clip keeps the warp in
//! `AudioExt::warps`, keyed by the rendered file, so a marker moved later
//! renders the take again from the recording with every marker (never a
//! render of a render), and the recorded take stays one click away under
//! TAKES. Everything else (the waveform, export, glue, the other tools)
//! plays a warped take like any other take.
//!
//! **Rendering.** The result is the recording in rigid pieces: every
//! output frame reads the recording a whole number of frames earlier or
//! later (`Piece::d`). An attack is therefore copied sample for sample,
//! never stretched, faded or smeared, and the plan is made once (on the
//! guide: the sum of the tracks, or the one chosen) and used for every
//! track of a multitrack recording, so the phase between microphones
//! stays exact. Two pieces meet in a short crossfade whose law follows
//! how alike the two sounds are there (linear where they are the same,
//! constant power where they are unrelated), so the level neither dips
//! nor bumps and there is no jump to click.
//!
//! - SLICE (drums, percussion): one join at the cut just before each hit
//!   (on a zero crossing), its crossfade wholly before the attack. Where
//!   two hits move apart the gap is filled with the ring of the hit
//!   before (looped when it is short), where they move together the hit
//!   before ends sooner. No silence, no attack twice.
//! - STRETCH (bass, guitar): what a note gains or loses is taken in its
//!   sustain, at least `KEEP_MS` after its attack, where the wave repeats
//!   itself (a whole number of periods, the best place and length found
//!   by correlation): that stretch is played twice or left out, joined
//!   with a 20 ms crossfade between two matching waves, so a held note
//!   neither gaps nor doubles and keeps its pitch. What is left (at most
//!   half a period) is joined at the cut before the next attack as in
//!   SLICE.
use crate::groove::zero_before;
use serde::{Deserialize, Serialize};

/// An attack and this much after it are never part of a STRETCH splice.
pub const KEEP_MS: f64 = 30.0;
/// A STRETCH splice's crossfade (ms).
const SPLICE_MS: f64 = 20.0;
/// The correlation window of a STRETCH splice (ms).
const CORR_MS: f64 = 30.0;
/// How far a STRETCH splice's length may differ from the move (ms): half
/// the period of a low E (41 Hz).
const SEARCH_MS: f64 = 12.5;
/// The longest sustain searched after an attack (ms).
const SUSTAIN_MS: f64 = 400.0;
/// A fill never reads this close after the attack before (ms).
const GUARD_MS: f64 = 25.0;
/// The shortest loop of a fill (ms).
const MIN_LOOP_MS: f64 = 6.0;
/// STRETCH: the crossfade at a cut (ms; SLICE uses CROSSFADE).
const RESIDUAL_MS: f64 = 6.0;
/// A STRETCH splice needs at least this match (0..1).
const MIN_MATCH: f64 = 0.85;

/// How the audio between hits moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    /// Cut before each hit and moved (drums).
    #[default]
    Slice,
    /// Each note's sustain made longer or shorter (bass, guitar).
    Stretch,
}

impl How {
    pub fn name(self) -> &'static str {
        match self {
            How::Slice => "SLICES",
            How::Stretch => "STRETCH",
        }
    }
}

/// What was played: QUANTIZE AUDIO's SOURCE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Drums,
    Bass,
    Guitar,
}

/// QUANTIZE AUDIO's SOURCE names (`Source::of`).
pub const SOURCES: [&str; 3] = ["DRUMS / PERCUSSION", "BASS", "GUITAR"];

impl Source {
    pub fn of(i: usize) -> Source {
        match i {
            1 => Source::Bass,
            2 => Source::Guitar,
            _ => Source::Drums,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Source::Drums => 0,
            Source::Bass => 1,
            Source::Guitar => 2,
        }
    }

    pub fn how(self) -> How {
        match self {
            Source::Drums => How::Slice,
            Source::Bass | Source::Guitar => How::Stretch,
        }
    }

    /// The shortest time between two hits it finds (ms).
    pub fn gap_ms(self) -> f32 {
        match self {
            Source::Drums => 40.0,
            Source::Bass => 70.0,
            Source::Guitar => 55.0,
        }
    }

    /// The SOURCE a track's name suggests (DRUMS when it says nothing).
    pub fn for_name(name: &str) -> Source {
        let n = name.to_lowercase();
        let words: Vec<&str> = n.split(|c: char| !c.is_alphanumeric()).collect();
        let has = |w: &[&str]| w.iter().any(|x| n.contains(x));
        let word = |w: &[&str]| words.iter().any(|x| w.contains(x));
        if has(&["kick", "bass drum", "bassdrum"]) {
            Source::Drums
        } else if has(&["bass", "basgitarr"]) || word(&["bas", "sub"]) {
            Source::Bass
        } else if has(&["gtr", "guit", "gitarr", "riff", "rhythm", "acoustic"])
            || word(&["lead", "di", "amp", "cab", "gt"])
        {
            Source::Guitar
        } else {
            Source::Drums
        }
    }
}

/// A clip's warp: take `file` is take `base` (frame `off` of it at frame
/// 0 of `file`) with each marker's hit moved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Warp {
    /// The rendered take (media/...).
    pub file: String,
    /// The take as recorded.
    pub base: String,
    pub off: u64,
    #[serde(default)]
    pub how: How,
    /// The frames of `file` the warp may change (outside it: as recorded).
    pub span: (u64, u64),
    /// The markers: (frame of the hit as recorded, frame it plays at),
    /// frames of `file`, both rising.
    pub marks: Vec<(u64, u64)>,
    /// The crossfade at each cut (frames).
    pub xf: u64,
}

impl Warp {
    /// Whether any marker moves.
    pub fn moves(&self) -> bool {
        self.marks.iter().any(|(f, t)| f != t)
    }

    /// The markers kept rising, apart and inside the span: one closer than
    /// `gap` frames to the one before goes.
    pub fn tidy(&mut self, gap: u64) {
        self.marks.sort_by_key(|m| m.0);
        let (s0, s1) = self.span;
        let mut out: Vec<(u64, u64)> = Vec::with_capacity(self.marks.len());
        for &(f, t) in &self.marks {
            if f <= s0 || f >= s1 || t <= s0 || t >= s1 {
                continue;
            }
            match out.last() {
                Some(l) if f < l.0 + gap || t < l.1 + gap => {}
                _ => out.push((f, t)),
            }
        }
        self.marks = out;
    }
}

/// One rigid piece of a render: from output frame `at` on, output frame
/// `o` reads input frame `o - d`; it comes in over the `xf` frames before
/// `at` (the piece before goes out over the same frames).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub at: i64,
    pub d: i64,
    pub xf: u64,
}

/// A plan: the pieces and, for each marker, the move it gets (a move may
/// be made smaller where two hits would collide).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub pieces: Vec<Piece>,
    pub moves: Vec<i64>,
}

fn frames(ms: f64, rate: u32) -> i64 {
    (ms * rate as f64 / 1000.0).round() as i64
}

/// The plan for warp `w` on guide `x` (frames of the rendered file, as
/// recorded; `rate` its rate). Pure and deterministic; STRETCH searches
/// on threads.
pub fn plan(x: &[f32], rate: u32, w: &Warp) -> Plan {
    let n = x.len() as i64;
    let ms = frames(1.0, rate).max(1);
    let xf = (w.xf.max(1) as i64).min(frames(30.0, rate).max(2));
    let s0 = (w.span.0 as i64).clamp(0, n);
    let s1 = (w.span.1 as i64).clamp(s0, n);
    // Anchors: (attack, cut, move); the span's edges stay.
    let mut an: Vec<(i64, i64, i64)> = vec![(s0, s0, 0)];
    let mut idx: Vec<Option<usize>> = vec![None];
    let mut marks: Vec<(usize, u64, u64)> = w
        .marks
        .iter()
        .enumerate()
        .map(|(i, m)| (i, m.0, m.1))
        .collect();
    marks.sort_by_key(|m| m.1);
    for (i, f, t) in marks {
        let f = f as i64;
        if f <= s0 + 2 * ms || f >= s1 - 2 * ms {
            continue;
        }
        let c = zero_before(x, (f - ms).max(0) as usize, ms as usize) as i64;
        let c = c.clamp(an.last().map(|a| a.0 + 1).unwrap_or(0), f);
        an.push((f, c, t as i64 - f));
        idx.push(Some(i));
    }
    an.push((s1, s1, 0));
    idx.push(None);
    // A hit moved toward the one before stops 2 ms and a crossfade after
    // that one's attack (the later one gives way); the span's edges never
    // move (then the one before them gives way).
    let room = |a_prev: i64, c: i64| (c - a_prev - xf - 2 * ms).max(0);
    for k in 1..an.len() - 1 {
        let r = room(an[k - 1].0, an[k].1);
        an[k].2 = an[k].2.max(an[k - 1].2 - r);
    }
    for k in (1..an.len() - 1).rev() {
        let r = room(an[k].0, an[k + 1].1);
        an[k].2 = an[k].2.min(an[k + 1].2 + r);
    }
    let mut moves = vec![0i64; w.marks.len()];
    for (k, i) in idx.iter().enumerate() {
        if let Some(i) = i {
            moves[*i] = an[k].2;
        }
    }
    // STRETCH: the sustain splice of each segment (independent, so on
    // threads).
    let segs: Vec<(i64, i64, i64, i64)> = an
        .windows(2)
        .map(|p| (p[0].0, p[1].1, p[0].2, p[1].2))
        .collect();
    let keep = frames(KEEP_MS, rate);
    let splices: Vec<Option<(i64, i64)>> = if w.how == How::Stretch {
        let find = |&(a, c, dk, dn): &(i64, i64, i64, i64)| {
            if dn == dk {
                return None;
            }
            let lo = if a == s0 { a } else { a + keep };
            let hi = (c - xf - ms).min(lo + frames(SUSTAIN_MS, rate));
            sustain(x, rate, lo, hi, dn - dk)
        };
        par_map(&segs, &find)
    } else {
        vec![None; segs.len()]
    };
    let guard = frames(GUARD_MS, rate);
    let min_loop = frames(MIN_LOOP_MS, rate).max(2 * xf);
    let sx = frames(SPLICE_MS, rate).max(2);
    // STRETCH: what is left at the cut (less than half a period) is a
    // longer crossfade, so the wave turns smoothly into its new phase.
    let cut_xf = if w.how == How::Stretch {
        xf.max(frames(RESIDUAL_MS, rate))
    } else {
        xf
    };
    let mut pieces: Vec<Piece> = Vec::new();
    for (k, &(a, c, dk, dn)) in segs.iter().enumerate() {
        let mut cur = dk;
        if let Some((t, l)) = splices[k] {
            pieces.push(Piece {
                at: t + cur + sx / 2,
                d: cur + l,
                xf: sx as u64,
            });
            cur += l;
        }
        if dn == cur {
            continue;
        }
        if dn < cur || c <= s0 || c >= s1 {
            // Together: the reading before ends sooner (never fading the
            // attack before).
            let at = c + dn.min(cur);
            let room = (at - (a + cur) - ms).max(1);
            pieces.push(Piece {
                at,
                d: dn,
                xf: cut_xf.min(room) as u64,
            });
            continue;
        }
        // Apart: the gap is filled from before the cut, looped when the
        // ring is shorter than the gap (built from the attack back).
        let lo = (a + guard)
            .max(a + (c - a) / 2)
            .min(c - xf - min_loop)
            .max(a + 1);
        let mut rev = Vec::new();
        let mut dd = dn;
        for _ in 0..256 {
            let s_min = lo + xf + dd;
            if s_min <= c + cur || c - lo - xf < xf {
                rev.push(Piece {
                    at: c + cur,
                    d: dd,
                    xf: xf as u64,
                });
                break;
            }
            rev.push(Piece {
                at: s_min,
                d: dd,
                xf: xf as u64,
            });
            dd = s_min - c;
        }
        rev.reverse();
        pieces.extend(rev);
    }
    pieces.sort_by_key(|p| p.at);
    Plan { pieces, moves }
}

/// `f` over `items` on up to 8 threads, in order.
fn par_map<T: Sync, R: Send + Clone>(items: &[T], f: &(dyn Fn(&T) -> R + Sync)) -> Vec<R> {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 8);
    if items.len() < 8 || threads == 1 {
        return items.iter().map(f).collect();
    }
    let chunk = items.len().div_ceil(threads);
    std::thread::scope(|s| {
        let hs: Vec<_> = items
            .chunks(chunk)
            .map(|c| s.spawn(move || c.iter().map(f).collect::<Vec<R>>()))
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    })
}

/// The decimation step for the splice search (about 6 kHz).
fn dec_step(rate: u32) -> usize {
    ((rate as f64 / 6000.0).round() as usize).max(1)
}

/// Normalised match of `x[p..p+w]` and `x[q..q+w]` with their energies
/// alike (1: the same wave).
fn score(x: &[f32], p: usize, q: usize, w: usize) -> f64 {
    let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
    for i in 0..w {
        let (a, b) = (x[p + i] as f64, x[q + i] as f64);
        ab += a * b;
        aa += a * a;
        bb += b * b;
    }
    if aa < 1e-12 || bb < 1e-12 {
        // Silence matches silence.
        return if aa < 1e-12 && bb < 1e-12 { 1.0 } else { 0.0 };
    }
    // A level change counts against it: a decaying note repeated from
    // where it was louder would swell like a new attack.
    let c = ab / (aa * bb).sqrt();
    c * (aa.min(bb) / aa.max(bb))
}

/// A STRETCH splice inside input `lo..hi` taking `j` frames (+: the
/// sound plays longer): (input frame where the reading jumps, its new
/// move minus the old), the jump within `SEARCH_MS` of `j` where the
/// wave matches itself best. None when nothing matches well enough.
fn sustain(x: &[f32], rate: u32, lo: i64, hi: i64, j: i64) -> Option<(i64, i64)> {
    let n = x.len() as i64;
    let (lo, hi) = (lo.max(0), hi.min(n));
    let h = frames(CORR_MS, rate) / 2;
    let search = frames(SEARCH_MS, rate);
    let span = hi - lo;
    if j == 0 || span < 2 * h + j.abs() + 4 {
        return None;
    }
    // Coarse: the sound decimated to about 6 kHz.
    let dstep = dec_step(rate) as i64;
    let dl = (lo / dstep) as usize;
    let dh = (hi / dstep) as usize;
    let y: Vec<f32> = (dl..dh)
        .map(|k| {
            let a = k * dstep as usize;
            let b = (a + dstep as usize).min(x.len());
            x[a..b].iter().sum::<f32>() / (b - a).max(1) as f32
        })
        .collect();
    let dhw = (h / dstep).max(4);
    let dj = j / dstep;
    let ds = (search / dstep).max(1);
    // It takes at least half the move (a shorter one is no help: what
    // is left goes to the cut).
    let half = (dj.abs() / 2).max(1);
    let (l_lo, l_hi) = if j > 0 {
        ((dj - ds).max(half), dj + ds)
    } else {
        (dj - ds, (dj + ds).min(-half))
    };
    let pstep = ((2.0 * rate as f64 / 1000.0) as i64 / dstep).max(1);
    let mut best: Option<(f64, i64, i64)> = None;
    let len = y.len() as i64;
    let mut t = 0i64;
    while t < len {
        for l in l_lo..=l_hi {
            // Compare the wave around t with the wave around t - l.
            let p = t - dhw;
            let q = t - l - dhw;
            if p < 0 || q < 0 || p + 2 * dhw > len || q + 2 * dhw > len {
                continue;
            }
            let s = score(&y, p as usize, q as usize, 2 * dhw as usize);
            if best.is_none_or(|b| s > b.0) {
                best = Some((s, t, l));
            }
        }
        t += pstep;
    }
    let (_, t, l) = best?;
    // Fine: full rate around the coarse match.
    let (t0, l0) = ((dl as i64 + t) * dstep, l * dstep);
    let mut fine: Option<(f64, i64, i64)> = None;
    let r = dstep * 2;
    for tt in (t0 - r * 2..=t0 + r * 2).step_by(dstep.max(1) as usize) {
        for ll in l0 - r..=l0 + r {
            if ll == 0 || (ll > 0) != (j > 0) || 2 * ll.abs() < j.abs() {
                continue;
            }
            let p = tt - h;
            let q = tt - ll - h;
            if p < lo || q < lo || p + 2 * h > hi || q + 2 * h > hi {
                continue;
            }
            let s = score(x, p as usize, q as usize, 2 * h as usize);
            if fine.is_none_or(|b| s > b.0) {
                fine = Some((s, tt, ll));
            }
        }
    }
    let (s, tt, ll) = fine?;
    (s >= MIN_MATCH).then_some((tt, ll))
}

/// Render `plan` on one channel `x` (as recorded; the result has its
/// length). Each crossfade's law follows the correlation of the two
/// sounds it joins on this channel.
pub fn render(x: &[f32], plan: &Plan) -> Vec<f32> {
    let n = x.len();
    let at = |i: i64| -> f32 {
        if i >= 0 && (i as usize) < n {
            x[i as usize]
        } else {
            0.0
        }
    };
    let mut out: Vec<f32> = x.to_vec();
    let ps = &plan.pieces;
    if ps.is_empty() {
        return out;
    }
    // Rigid parts.
    for (i, p) in ps.iter().enumerate() {
        let a = p.at.max(0);
        let b = ps
            .get(i + 1)
            .map(|q| q.at)
            .unwrap_or(n as i64)
            .min(n as i64);
        for o in a..b {
            out[o as usize] = at(o - p.d);
        }
    }
    // Crossfades (the frames before each piece).
    for (i, p) in ps.iter().enumerate() {
        let prev_at = if i > 0 { ps[i - 1].at } else { i64::MIN };
        let prev_d = if i > 0 { ps[i - 1].d } else { 0 };
        let a = (p.at - p.xf as i64).max(prev_at).max(0);
        let b = p.at.min(n as i64);
        if b <= a {
            continue;
        }
        let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
        for o in a..b {
            let (u, v) = (at(o - prev_d) as f64, at(o - p.d) as f64);
            ab += u * v;
            aa += u * u;
            bb += v * v;
        }
        let r = if aa > 1e-15 && bb > 1e-15 {
            (ab / (aa * bb).sqrt()).clamp(-0.6, 1.0)
        } else {
            1.0
        };
        let len = (b - a) as f64;
        for o in a..b {
            let t = ((o - a) as f64 + 0.5) / len;
            let (ga, gb) = (1.0 - t, t);
            let norm = (ga * ga + gb * gb + 2.0 * r * ga * gb).sqrt().max(1e-9);
            let v = (ga / norm) as f32 * at(o - prev_d) + (gb / norm) as f32 * at(o - p.d);
            out[o as usize] = v;
        }
    }
    out
}

/// Every channel with the same plan.
pub fn render_chans(chans: &[Vec<f32>], plan: &Plan) -> Vec<Vec<f32>> {
    chans.iter().map(|c| render(c, plan)).collect()
}

/// The hits of `x` for SOURCE `src` at SENSITIVITY `sens` (0..1): attack
/// frames, rising, each on the first frame of its attack.
///
/// DRUMS: the level jumps and spectral flux of `groove::hits`, each set
/// back from its loud part to where the hit starts. BASS and GUITAR: the
/// spectral flux finds where something new starts (a pluck, a chord, a
/// palm mute, but also a note played legato or slid into, louder or not);
/// each is then found to the frame where the wave stops repeating itself
/// (the sound one period earlier no longer predicts it), and one where
/// it keeps repeating (a distorted chord swelling, a wobble) is no hit.
pub fn detect(x: &[f32], rate: u32, src: Source, sens: f32) -> Vec<u64> {
    let f = crate::audiotools::analyze(&[x.to_vec()], rate, &mut |_| {});
    let gap = src.gap_ms();
    let sens = sens.clamp(0.0, 1.0);
    let flux = crate::audiotools::transients(&f, sens, gap);
    let gapf = (gap as f64 * rate as f64 / 1000.0) as u64;
    let mut h: Vec<u64> = if src == Source::Drums {
        crate::groove::hits(x, rate, sens, gap, &flux)
            .into_iter()
            .map(|a| start_of(x, a, rate))
            .collect()
    } else {
        let mut cand = crate::groove::hits(x, rate, sens, gap, &[]);
        cand.extend(flux.iter().copied());
        cand.sort_unstable();
        let found: Vec<u64> = par_map(&cand, &|c: &u64| new_note(x, *c, rate, sens))
            .into_iter()
            .flatten()
            .collect();
        found
    };
    h.sort_unstable();
    let mut out: Vec<u64> = Vec::with_capacity(h.len());
    for a in h {
        match out.last() {
            Some(l) if a < l + gapf => {}
            _ => out.push(a),
        }
    }
    out
}

/// The period (frames) of `x` in the `w` frames before `end` (YIN's
/// cumulative mean normalised difference on the sound decimated to about
/// 12 kHz; 36 Hz to 800 Hz), 0 when it is not periodic there.
fn period(x: &[f32], end: i64, w: i64, rate: u32) -> i64 {
    let dstep = ((rate as f64 / 12000.0).round() as i64).max(1);
    let r = rate as f64 / dstep as f64;
    let (tmin, tmax) = ((r / 800.0) as i64, (r / 36.0).ceil() as i64);
    let wd = w / dstep;
    let start = end - (wd + tmax) * dstep;
    if start < 0 || tmax <= tmin + 2 {
        return 0;
    }
    let y: Vec<f32> = (0..wd + tmax)
        .map(|k| {
            let a = (start + k * dstep) as usize;
            x[a..a + dstep as usize].iter().sum::<f32>() / dstep as f32
        })
        .collect();
    let base = tmax as usize;
    let mut d = vec![0.0f64; tmax as usize + 1];
    for (t, slot) in d.iter_mut().enumerate().skip(1) {
        let mut acc = 0.0f64;
        for i in base..base + wd as usize {
            let v = (y[i] - y[i - t]) as f64;
            acc += v * v;
        }
        *slot = acc;
    }
    let mut run = 0.0f64;
    let mut cm = vec![1.0f64; d.len()];
    for t in 1..d.len() {
        run += d[t];
        cm[t] = if run > 0.0 {
            d[t] * t as f64 / run
        } else {
            1.0
        };
    }
    // The lag that predicts the sound best (a whole number of periods),
    // when it does so well enough.
    let (t, v) = (tmin.max(2) as usize..tmax as usize)
        .map(|t| (t, cm[t]))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0, 1.0));
    let pick = (v < 0.3).then_some(t);
    let Some(t) = pick else { return 0 };
    // Back to full rate: the best lag near it.
    let t0 = t as i64 * dstep;
    let wl = w.min(end - t0 - dstep);
    if wl <= 0 {
        return 0;
    }
    (t0 - dstep..=t0 + dstep)
        .filter(|t| *t > 0 && end - wl - t >= 0)
        .map(|t| {
            let mut e = 0.0f64;
            for i in end - wl..end {
                let v = (x[i as usize] - x[(i - t) as usize]) as f64;
                e += v * v;
            }
            (e, t)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|p| p.1)
        .unwrap_or(0)
}

/// The first frame of the hit whose attack (its first loud frame) is
/// `a`: back from there, at most 4 ms, while the sound is still clearly
/// above what was ringing before.
fn start_of(x: &[f32], a: u64, rate: u32) -> u64 {
    let n = x.len();
    let a = (a as usize).min(n.saturating_sub(1));
    let ms = (rate as usize / 1000).max(1);
    let q = (ms / 4).max(1);
    let peak = x[a..(a + 5 * ms).min(n)]
        .iter()
        .fold(0.0f32, |m, v| m.max(v.abs()));
    let before = x[a.saturating_sub(15 * ms)..a.saturating_sub(5 * ms)]
        .iter()
        .fold(0.0f32, |m, v| m.max(v.abs()));
    let floor = (peak * 0.04).max(before * 1.5);
    let mut i = a;
    let lim = a.saturating_sub(4 * ms);
    while i > lim + q {
        let w = x[i - q..i].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if w <= floor {
            break;
        }
        i -= q;
    }
    // The first frame of that quarter millisecond that is above it.
    (i.saturating_sub(q)..=a)
        .find(|k| x[*k].abs() > floor)
        .unwrap_or(i) as u64
}

/// A new note near `c` (a flux onset, often up to 15 ms early, or a
/// level jump): the frame from which the wave one period before stops
/// predicting it, or where the sound starts after silence. None when the
/// wave keeps repeating (no new note).
fn new_note(x: &[f32], c: u64, rate: u32, sens: f32) -> Option<u64> {
    let n = x.len() as i64;
    let ms = frames(1.0, rate).max(1);
    let c = c as i64;
    let (s0, s1) = ((c - 15 * ms).max(0), (c + 35 * ms).min(n));
    if s1 <= s0 + 4 * ms {
        return None;
    }
    let lvl = |a: i64, b: i64| -> f32 {
        let (a, b) = (a.max(0) as usize, (b.min(n)).max(a.max(0)) as usize);
        x[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()))
    };
    let peak = lvl(s0, s1 + 20 * ms);
    if peak < 1e-4 {
        return None;
    }
    // What plays before: its period (36 Hz to 800 Hz, YIN on 25 ms).
    let r1 = s0;
    let r0 = r1 - 60 * ms;
    let before = lvl(r1 - 30 * ms, r1);
    if r0 < 0 || before < peak * 0.03 {
        // Out of (near) silence: where the sound starts.
        let th = (peak * 0.05).max(before * 3.0);
        let k = (s0..s1).find(|k| x[*k as usize].abs() > th)?;
        return Some(k as u64);
    }
    let t = period(x, r1, 25 * ms, rate);
    if t == 0 {
        // Not periodic before: a rise in level marks the new sound.
        let th = before * (2.0 + 2.0 * (1.0 - sens));
        let k = (s0..s1).find(|k| x[*k as usize].abs() > th)?;
        return Some(start_of(x, k as u64, rate));
    }
    // The prediction error over a millisecond, every quarter of one.
    let q = (ms / 4).max(1);
    let err = |a: i64| -> f64 {
        let (mut e, mut l) = (0.0f64, 0.0f64);
        for i in a..(a + ms).min(n) {
            let (u, v) = (x[i as usize] as f64, x[(i - t) as usize] as f64);
            e += (u - v).abs();
            l += u.abs() + v.abs();
        }
        if l < 1e-9 {
            0.0
        } else {
            2.0 * e / l
        }
    };
    let mut refe: Vec<f64> = (0..((r1 - r0 - t) / q).max(1))
        .map(|k| r1 - q * (k + 1))
        .filter(|a| a - t >= 0)
        .map(err)
        .collect();
    refe.sort_by(|a, b| a.total_cmp(b));
    let base = refe.get(refe.len() / 2).copied().unwrap_or(0.0);
    let th = (base * 3.0).max(0.45 - 0.2 * sens as f64);
    let steps: Vec<(i64, f64)> = (0..(s1 - s0) / q)
        .map(|k| s0 + k * q)
        .filter(|a| a - t >= 0 && a + ms <= n)
        .map(|a| (a, err(a)))
        .collect();
    // The first place it stays over the line for 2 ms.
    let hold = (2 * ms / q) as usize;
    // (Or a millisecond far over it: a pick on a string still ringing
    // stops it for a moment, the same chord picked again.)
    let avg = |k: usize, h: usize| steps[k..k + h].iter().map(|s| s.1).sum::<f64>() / h as f64;
    let k = (0..steps.len().saturating_sub(hold)).find(|&k| {
        steps[k].1 > th && (avg(k, hold) > th || avg(k, hold / 2) > (2.5 * th).min(1.0))
    });
    // Back to where the error left the ringing's own (the millisecond
    // measured from there first holds the new sound at its end).
    // A short burst over the line just before (or alone: the same
    // chord picked again on strings still ringing) is where it started.
    let burst =
        (0..steps.len().saturating_sub(1)).find(|&i| steps[i].1 > th && steps[i + 1].1 > th);
    let reach = (8 * ms / q) as usize;
    let k = match (k, burst) {
        (Some(k), Some(b)) if b < k && k - b <= reach => Some(b),
        (Some(k), _) => Some(k),
        (None, b) => b,
    };
    let predicted = k.map(|k| {
        let mut j = k;
        while j > 0 && steps[j - 1].1 > (base * 1.5).max(0.04) {
            j -= 1;
        }
        steps[j].0 + ms - q
    });
    let at = predicted?;
    // The sound stopping (or dying away) is no new note.
    let rms = |a: i64, b: i64| -> f64 {
        let (a, b) = (a.max(0) as usize, b.clamp(a.max(0), n) as usize);
        (x[a..b].iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / (b - a).max(1) as f64).sqrt()
    };
    if rms(at + 2 * ms, at + 15 * ms) < 0.3 * rms(at - 15 * ms, at) {
        return None;
    }
    Some(at.max(0) as u64)
}

/// The warp of the take clip `c` plays (None: a take as recorded).
pub fn warp_of(c: &crate::model::Clip) -> Option<&Warp> {
    let crate::model::ClipData::Audio { ext, .. } = &c.data else {
        return None;
    };
    let t = c.audio()?;
    ext.warps.iter().find(|w| w.file == t.file)
}

/// The recording under clip `c`: its file and its frame at clip frame 0.
pub fn base_of(c: &crate::model::Clip) -> Option<(String, u64)> {
    let t = c.audio()?;
    Some(match warp_of(c) {
        Some(w) => (w.base.clone(), w.off + t.src),
        None => (t.file.clone(), t.src),
    })
}

/// 1.12.1: the take clip `c` plays (a warped take's `*-warp.wav`, else the
/// recording): its file and its frame at clip frame 0. TIMING CHECK and
/// `nirudaw timing` measure this, QUANTIZE AUDIO reads `base_of`.
pub fn played_of(c: &crate::model::Clip) -> Option<(String, u64)> {
    let t = c.audio()?;
    Some((t.file.clone(), t.src))
}

/// The markers of clip `c`'s warp in frames of the clip (where the hit
/// is as recorded, where it plays), with the warp.
pub fn clip_marks(c: &crate::model::Clip) -> Option<(Vec<(i64, i64)>, &Warp)> {
    let w = warp_of(c)?;
    let src = c.audio()?.src as i64;
    Some((
        w.marks
            .iter()
            .map(|(f, t)| (*f as i64 - src, *t as i64 - src))
            .collect(),
        w,
    ))
}

/// QUANTIZE AUDIO's markers: hits `hits` (frames of the clip) of a clip
/// whose frame 0 is frame `h0` of the take and sample `s0` of the
/// project, moved toward the grid of `q`.
pub fn quant_marks(
    hits: &[u64],
    h0: u64,
    s0: f64,
    tm: &crate::tempo::TempoMap,
    q: &crate::groove::Quant,
) -> Vec<(u64, u64)> {
    let d = crate::groove::moves(hits, s0, tm, q);
    hits.iter()
        .zip(d)
        .map(|(a, m)| (a + h0, (*a as i64 + h0 as i64 + m).max(0) as u64))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;

//! CLEAN TOMS (1.5.2): the bleed between a close mic's own hits is
//! turned down with the clip's gain envelope, while every hit keeps its
//! natural tail.
//!
//! How it works (docs/NIRUDAW-DESIGN.md, "CLEAN TOMS"):
//! 1. The clip is read in 1 ms frames: the peak of the SOURCE's band
//!    (a tom's body, a kick's thump, a snare's crack) and the full-band
//!    power.
//! 2. A hit candidate is a fast rise of the band level. The loud ones are
//!    the mic's own hits, the quiet ones bleed: the candidates' peaks are
//!    split in two groups and the threshold sits between them
//!    (SENSITIVITY moves it). With other tracks of the edit group as
//!    references, a candidate that is much louder in another mic than
//!    the hits usually are is bleed from that drum.
//! 3. The bleed floor is the level between hits. Each hit's own decay is
//!    fitted (a straight line in dB, an exponential tail) and the
//!    envelope closes only where that tail has sunk to the floor, where
//!    the bleed masks it, then fades over FADE to FLOOR. A gate closes
//!    at a fixed threshold instead and cuts the tail while it is still
//!    louder than the bleed.
//! 4. Each open hit is four envelope points: floor, open (LOOKAHEAD
//!    before the attack, a 1 ms fade in), close, floor. Hits closer than
//!    a fade stay open between them.
//!
//! Nothing here writes audio: the result is an editable gain envelope.

use niruaudio::dsp::{Biquad, Shape};

/// The SOURCE choices.
pub const SOURCES: [&str; 4] = ["TOM", "KICK", "SNARE", "OTHER"];

/// What a SOURCE starts with: the band its hits are found in and the
/// closing fade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Defaults {
    pub band: (f32, f32),
    pub fade_ms: f32,
    pub look_ms: f32,
}

/// The defaults of SOURCE `i` (`SOURCES`).
pub fn defaults(i: usize) -> Defaults {
    match i {
        // A tom's body and its long ring.
        0 => Defaults {
            band: (55.0, 450.0),
            fade_ms: 180.0,
            look_ms: 3.0,
        },
        // A kick's thump; the click is above it but starts together.
        1 => Defaults {
            band: (30.0, 160.0),
            fade_ms: 120.0,
            look_ms: 3.0,
        },
        // A snare's body and crack.
        2 => Defaults {
            band: (150.0, 6000.0),
            fade_ms: 100.0,
            look_ms: 2.0,
        },
        _ => Defaults {
            band: (40.0, 12000.0),
            fade_ms: 150.0,
            look_ms: 3.0,
        },
    }
}

/// The SOURCE a track name suggests (TOM when nothing does).
pub fn source_for(name: &str) -> usize {
    let n = name.to_uppercase();
    if n.contains("KICK") || n.contains("BD") || n.contains("BASSDRUM") {
        1
    } else if n.contains("SNARE") || n.contains("SN") || n.contains("SD") {
        2
    } else if n.contains("TOM") || n.contains("FT") || n.contains("RACK") {
        0
    } else if n.contains("HAT") || n.contains("HH") || n.contains("RIDE") {
        3
    } else {
        0
    }
}

/// The dialog's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// `SOURCES` index.
    pub source: usize,
    /// 0..100: 50 puts the threshold between the loud and the quiet
    /// candidates; more finds quieter hits.
    pub sens: f32,
    /// The gain between hits, dB (-80 is as good as silent).
    pub floor_db: f32,
    /// The closing fade, ms.
    pub fade_ms: f32,
    /// How early the envelope opens before an attack, ms.
    pub look_ms: f32,
}

impl Settings {
    pub fn of(source: usize) -> Settings {
        let d = defaults(source);
        Settings {
            source,
            sens: 50.0,
            floor_db: -40.0,
            fade_ms: d.fade_ms,
            look_ms: d.look_ms,
        }
    }
}

/// The opening fade: from the floor to 0 dB, ending LOOKAHEAD before the
/// attack.
pub const FADE_IN_MS: f32 = 1.0;
/// The shortest a hit stays fully open.
const MIN_HOLD_MS: usize = 30;
/// The longest a tail is followed.
const MAX_TAIL_MS: usize = 4000;
/// A candidate: the band level rises this much above its peak hold.
const RISE_DB: f32 = 10.0;
/// The peak hold's release (dB per 1 ms frame).
const REL_DB_PER_MS: f32 = 0.3;
/// Candidates closer than this are one.
const DEAD_MS: usize = 25;
/// Silence (digital) below this is not counted as bleed.
const QUIET_DB: f32 = -100.0;

/// The clip read in 1 ms frames.
#[derive(Clone, Debug, Default)]
pub struct Levels {
    pub rate: u32,
    /// Samples per frame.
    pub hop: usize,
    pub source: usize,
    /// The band's peak, dB per frame.
    pub band: Vec<f32>,
    /// The full-band power (linear mean square) per frame.
    pub pow: Vec<f32>,
    /// The references' band peaks, dB per frame.
    pub refs: Vec<Vec<f32>>,
}

fn band_peaks(x: &[f32], rate: u32, band: (f32, f32), hop: usize) -> Vec<f32> {
    let sr = rate as f32;
    let mut hp = Biquad::default();
    hp.design(Shape::HighPass, sr, band.0, 0.707, 0.0);
    let mut lp = Biquad::default();
    lp.design(Shape::LowPass, sr, band.1.min(sr * 0.45), 0.707, 0.0);
    x.chunks(hop)
        .map(|c| {
            let mut pk = 0f32;
            for &s in c {
                let y = lp.tick(hp.tick(if s.is_finite() { s } else { 0.0 }));
                pk = pk.max(y.abs());
            }
            db(pk)
        })
        .collect()
}

fn db(a: f32) -> f32 {
    if a <= 1e-9 {
        -180.0
    } else {
        20.0 * a.log10()
    }
}

fn pow_db(p: f32) -> f32 {
    if p <= 1e-18 {
        -180.0
    } else {
        10.0 * p.log10()
    }
}

/// Read `own` (and the references, the same frames on other mics) for
/// SOURCE `source`.
pub fn levels(own: &[f32], refs: &[Vec<f32>], rate: u32, source: usize) -> Levels {
    let hop = (rate as usize / 1000).max(1);
    let band = defaults(source).band;
    Levels {
        rate,
        hop,
        source,
        band: band_peaks(own, rate, band, hop),
        pow: own
            .chunks(hop)
            .map(|c| c.iter().map(|s| s * s).sum::<f32>() / c.len().max(1) as f32)
            .collect(),
        refs: refs
            .iter()
            .map(|r| band_peaks(r, rate, band, hop))
            .collect(),
    }
}

/// A hit candidate.
#[derive(Clone, Debug, PartialEq)]
pub struct Cand {
    /// The attack (sample of the range).
    pub attack: u64,
    /// The band peak just after it, dB.
    pub peak_db: f32,
    /// The band peak here minus the loudest reference's (dB; None without
    /// references).
    pub lead: Option<f32>,
    /// Found to be the mic's own hit.
    pub hit: bool,
    /// The user's choice (a click on its mark): Some(true) open it,
    /// Some(false) leave it closed.
    pub forced: Option<bool>,
    /// Where the closing fade starts and ends (samples of the range;
    /// open hits only, else 0).
    pub close: u64,
    pub end: u64,
}

impl Cand {
    /// Whether the envelope opens for it.
    pub fn open(&self) -> bool {
        self.forced.unwrap_or(self.hit)
    }
}

/// What the dialog shows and applies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub cands: Vec<Cand>,
    /// The bleed between hits (10 ms power, dB).
    pub floor_db: f32,
    /// The hit threshold (band peak, dB).
    pub threshold_db: f32,
}

impl Found {
    pub fn hits(&self) -> usize {
        self.cands.iter().filter(|c| c.open()).count()
    }
}

/// 10 ms power in dB around each frame (a running mean over 10 frames).
fn rms10(pow: &[f32]) -> Vec<f32> {
    let n = pow.len();
    let mut out = vec![-180.0; n];
    let mut acc = 0f64;
    for i in 0..n {
        acc += pow[i] as f64;
        if i >= 10 {
            acc -= pow[i - 10] as f64;
        }
        let k = (i + 1).min(10);
        out[i] = pow_db((acc / k as f64).max(0.0) as f32);
    }
    out
}

/// The attack sample of a candidate at frame `k`: the first sample, a few
/// frames around it, that reaches a quarter of the peak that follows.
fn attack_of(mono: &[f32], k: usize, hop: usize) -> u64 {
    let s0 = k.saturating_sub(3) * hop;
    let pe = ((k + 10) * hop).min(mono.len());
    let pk = mono[(k * hop).min(pe)..pe]
        .iter()
        .fold(0f32, |m, v| m.max(v.abs()));
    if pk <= 0.0 {
        return (k * hop) as u64;
    }
    let lim = pk * 0.25;
    let e = ((k + 3) * hop).min(mono.len());
    (s0..e).find(|&i| mono[i].abs() >= lim).unwrap_or(k * hop) as u64
}

/// Two groups of values (1-D k-means): the centres (low, high).
fn two_means(v: &[f32]) -> (f32, f32) {
    let mut lo = v.iter().cloned().fold(f32::INFINITY, f32::min);
    let mut hi = v.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    for _ in 0..20 {
        let mid = (lo + hi) / 2.0;
        let (mut sl, mut nl, mut sh, mut nh) = (0f32, 0, 0f32, 0);
        for &x in v {
            if x < mid {
                sl += x;
                nl += 1;
            } else {
                sh += x;
                nh += 1;
            }
        }
        if nl > 0 {
            lo = sl / nl as f32;
        }
        if nh > 0 {
            hi = sh / nh as f32;
        }
    }
    (lo, hi)
}

fn median(mut v: Vec<f32>) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

/// The hits of `lv` (`mono`: the clip's sound, for the exact attacks).
/// `forced` carries the user's choices over (by attack, within 5 ms).
pub fn find(lv: &Levels, mono: &[f32], s: &Settings, forced: &[(u64, bool)]) -> Found {
    let n = lv.band.len();
    let hop = lv.hop.max(1);
    let mut cands: Vec<Cand> = Vec::new();
    let mut last: Option<usize> = None;
    // A peak hold with a short release: a tone's zero crossings inside a
    // frame and the noise's frame to frame wobble never look like a rise.
    let mut hold = -180f32;
    let mut k = 0;
    while k < n {
        let lo = hold;
        hold = lv.band[k].max(hold - REL_DB_PER_MS);
        if lv.band[k] > -90.0 && lv.band[k] - lo >= RISE_DB {
            if last.is_some_and(|l| k - l < DEAD_MS) {
                k += 1;
                continue;
            }
            let w = (k + 20).min(n);
            let peak = lv.band[k..w].iter().cloned().fold(f32::MIN, f32::max);
            let lead = if lv.refs.is_empty() {
                None
            } else {
                let a = k.saturating_sub(2);
                let r = lv
                    .refs
                    .iter()
                    .map(|r| {
                        r[a.min(r.len())..w.min(r.len())]
                            .iter()
                            .cloned()
                            .fold(-180.0, f32::max)
                    })
                    .fold(-180.0, f32::max);
                Some(peak - r)
            };
            hold = lv.band[k..w].iter().cloned().fold(hold, f32::max);
            cands.push(Cand {
                attack: attack_of(mono, k, hop),
                peak_db: peak,
                lead,
                hit: false,
                forced: None,
                close: 0,
                end: 0,
            });
            last = Some(k);
            k = w.max(k + 1);
            continue;
        }
        k += 1;
    }
    // The threshold between the quiet (bleed) and loud (own) candidates.
    let peaks: Vec<f32> = cands.iter().map(|c| c.peak_db).collect();
    let mut thr = if peaks.is_empty() {
        0.0
    } else {
        let (lo, hi) = two_means(&peaks);
        if hi - lo >= 6.0 {
            (lo + hi) / 2.0
        } else {
            lo - 1.0
        }
    };
    thr += (50.0 - s.sens.clamp(0.0, 100.0)) / 50.0 * 10.0;
    for c in cands.iter_mut() {
        c.hit = c.peak_db >= thr;
    }
    // Bleed from a drum that is much louder in its own mic.
    if let Some(m) = median(
        cands
            .iter()
            .filter(|c| c.hit)
            .filter_map(|c| c.lead)
            .collect(),
    ) {
        for c in cands.iter_mut() {
            if c.lead.is_some_and(|l| l < m - 9.0) {
                c.hit = false;
            }
        }
    }
    let near = (lv.rate as u64 / 200).max(1);
    for c in cands.iter_mut() {
        c.forced = forced
            .iter()
            .find(|(a, _)| a.abs_diff(c.attack) <= near)
            .map(|x| x.1);
    }
    let r10 = rms10(&lv.pow);
    // The bleed floor: the level outside the hits (and their first 150 ms).
    let mut inside = vec![false; n];
    for c in cands.iter().filter(|c| c.open()) {
        let f = c.attack as usize / hop;
        for x in inside
            .iter_mut()
            .take((f + 150).min(n))
            .skip(f.saturating_sub(10))
        {
            *x = true;
        }
    }
    let out: Vec<f32> = r10
        .iter()
        .zip(&inside)
        .filter(|(v, i)| !**i && **v > QUIET_DB)
        .map(|(v, _)| *v)
        .collect();
    let floor_db = median(out)
        .or_else(|| {
            let mut all: Vec<f32> = r10.iter().cloned().filter(|v| *v > QUIET_DB).collect();
            all.sort_by(f32::total_cmp);
            all.get(all.len() / 5).copied()
        })
        .unwrap_or(-120.0);
    // Each open hit's tail.
    let open: Vec<usize> = (0..cands.len()).filter(|&i| cands[i].open()).collect();
    for (j, &i) in open.iter().enumerate() {
        let f = cands[i].attack as usize / hop;
        let next = open
            .get(j + 1)
            .map(|&x| cands[x].attack as usize / hop)
            .unwrap_or(n)
            .min(f + MAX_TAIL_MS)
            .min(n);
        let tc = tail_end(&r10, f, next, floor_db);
        let close = (tc * hop) as u64;
        let fade = (s.fade_ms.max(1.0) * lv.rate as f32 / 1000.0) as u64;
        cands[i].close = close;
        cands[i].end = close + fade;
    }
    Found {
        cands,
        floor_db,
        threshold_db: thr,
    }
}

/// The frame where the hit at frame `f` has sunk into the floor: its
/// decay fitted in dB (an exponential tail) and followed to `floor`.
/// Never before MIN_HOLD_MS and never past `next`.
fn tail_end(r10: &[f32], f: usize, next: usize, floor: f32) -> usize {
    let n = r10.len();
    if f >= n {
        return f;
    }
    let hold = (f + MIN_HOLD_MS).min(next);
    // The tail's top: the loudest frame of the first 30 ms.
    let w = (f + 30).min(n).max(f + 1);
    let (kp, _) =
        r10[f..w].iter().enumerate().fold(
            (0, f32::MIN),
            |m, (i, v)| if *v > m.1 { (i, *v) } else { m },
        );
    let kp = f + kp;
    // The part of the tail well above the floor.
    let start = kp + 5;
    let mut stop = start;
    while stop < next && stop < n && r10[stop] > floor + 6.0 {
        stop += 1;
    }
    if stop >= next {
        return next;
    }
    let pts: Vec<(f64, f64)> = (start..stop).map(|i| (i as f64, r10[i] as f64)).collect();
    if pts.len() >= 5 {
        let m = pts.len() as f64;
        let sx: f64 = pts.iter().map(|p| p.0).sum();
        let sy: f64 = pts.iter().map(|p| p.1).sum();
        let sxx: f64 = pts.iter().map(|p| p.0 * p.0).sum();
        let sxy: f64 = pts.iter().map(|p| p.0 * p.1).sum();
        let den = m * sxx - sx * sx;
        if den.abs() > 1e-9 {
            let slope = (m * sxy - sx * sy) / den;
            let icpt = (sy - slope * sx) / m;
            if slope < -0.002 {
                // Where the fitted tail meets the floor.
                let t = ((floor as f64 - icpt) / slope).ceil();
                if t.is_finite() {
                    let t = (t.max(0.0) as usize).max(stop);
                    return t.max(hold).min(next);
                }
            }
        }
    }
    // No clean decay: where the level stays at the floor for 20 ms.
    let mut run = 0;
    for (i, v) in r10.iter().enumerate().take(next).skip(stop) {
        if *v <= floor + 1.0 {
            run += 1;
            if run >= 20 {
                return (i + 1 - run).max(hold);
            }
        } else {
            run = 0;
        }
    }
    next.max(hold)
}

/// The gain envelope (samples of the range, dB) for `found`; the range
/// is `len` samples long.
pub fn envelope(found: &Found, s: &Settings, rate: u32, len: u64) -> Vec<(u64, f32)> {
    let ms = |m: f32| (m.max(0.0) * rate as f32 / 1000.0).round() as u64;
    let fl = s.floor_db.clamp(-90.0, 0.0);
    // Open spans: (fade in start, fully open, close, end).
    let mut spans: Vec<(u64, u64, u64, u64)> = Vec::new();
    for c in found.cands.iter().filter(|c| c.open()) {
        let o1 = c.attack.saturating_sub(ms(s.look_ms));
        let o0 = o1.saturating_sub(ms(FADE_IN_MS));
        let close = c.close.max(o1).min(len);
        let end = c.end.max(close).min(len);
        if let Some(l) = spans.last_mut() {
            if o0 <= l.3 {
                // Still ringing (or fading): it stays open until this one ends.
                l.2 = l.2.max(close);
                l.3 = l.3.max(end);
                continue;
            }
        }
        spans.push((o0, o1, close, end));
    }
    let mut env = Vec::with_capacity(spans.len() * 4);
    for (o0, o1, cl, e) in spans {
        if o1 == 0 {
            env.push((0, 0.0));
        } else {
            env.push((o0, fl));
            env.push((o1, 0.0));
        }
        env.push((cl, 0.0));
        if e > cl {
            env.push((e, fl));
        }
    }
    env.dedup_by(|a, b| a.0 == b.0);
    env
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::env_at;
    use niruaudio::dsp::Noise;

    const SR: u32 = 48_000;

    /// A tom hit: a 100 Hz tone with a little pitch drop, decaying with
    /// time constant `tau` seconds.
    fn tom(len: usize, at: usize, amp: f32, tau: f32) -> Vec<f32> {
        let mut v = vec![0.0; len];
        let mut ph = 0f32;
        for (i, x) in v.iter_mut().enumerate().skip(at) {
            let t = (i - at) as f32 / SR as f32;
            let f = 95.0 + 20.0 * (-t / 0.05).exp();
            ph += std::f32::consts::TAU * f / SR as f32;
            *x = amp * (-t / tau).exp() * ph.sin();
        }
        v
    }

    /// A snare hit (noise and a 200 Hz body), short.
    fn snare(v: &mut [f32], at: usize, amp: f32, seed: u32) {
        let mut nz = Noise::new(seed);
        for i in at..(at + SR as usize / 4).min(v.len()) {
            let t = (i - at) as f32 / SR as f32;
            let e = (-t / 0.04).exp();
            v[i] += amp * e * (0.7 * nz.next() + 0.5 * (std::f32::consts::TAU * 200.0 * t).sin());
        }
    }

    pub(crate) struct Kit {
        pub tom_only: Vec<f32>,
        pub bleed: Vec<f32>,
        pub mic: Vec<f32>,
        pub snare_mic: Vec<f32>,
        pub hits: Vec<usize>,
    }

    /// 8 s: three tom hits on the tom mic, a snare every half second
    /// bleeding in at -26 dB against its own mic, and a cymbal wash.
    pub(crate) fn kit() -> Kit {
        let len = SR as usize * 8;
        let hits = vec![SR as usize, SR as usize * 3 + 1234, SR as usize * 11 / 2];
        let mut tom_only = vec![0.0; len];
        for &h in &hits {
            for (a, b) in tom_only.iter_mut().zip(tom(len, h, 0.7, 0.25)) {
                *a += b;
            }
        }
        let mut bleed = vec![0.0; len];
        let mut snare_mic = vec![0.0; len];
        let mut nz = Noise::new(99);
        for (i, b) in bleed.iter_mut().enumerate() {
            *b = 0.003 * nz.next();
            snare_mic[i] = 0.006 * nz.next();
        }
        let mut k = SR as usize / 4;
        let mut seed = 5;
        while k < len {
            snare(&mut bleed, k, 0.035, seed);
            snare(&mut snare_mic, k, 0.7, seed);
            k += SR as usize / 2;
            seed += 1;
        }
        // The tom bleeds into the snare mic too.
        for (s, t) in snare_mic.iter_mut().zip(&tom_only) {
            *s += 0.08 * t;
        }
        let mic: Vec<f32> = tom_only.iter().zip(&bleed).map(|(a, b)| a + b).collect();
        Kit {
            tom_only,
            bleed,
            mic,
            snare_mic,
            hits,
        }
    }

    fn energy(x: &[f32]) -> f64 {
        x.iter().map(|v| (*v as f64) * (*v as f64)).sum()
    }

    fn apply(x: &[f32], env: &[(u64, f32)]) -> Vec<f32> {
        x.iter()
            .enumerate()
            .map(|(i, v)| v * 10f32.powf(env_at(env, i as u64) / 20.0))
            .collect()
    }

    fn db10(a: f64, b: f64) -> f64 {
        10.0 * (a / b).log10()
    }

    /// When the clean tom's tail falls to the bleed's 10 ms level.
    fn tail_meets_bleed(k: &Kit, h: usize) -> usize {
        let bleed_db = {
            let p = energy(&k.bleed) / k.bleed.len() as f64;
            10.0 * p.log10()
        };
        let w = SR as usize / 100;
        let mut i = h + w;
        while i + w < k.tom_only.len() {
            let p = energy(&k.tom_only[i..i + w]) / w as f64;
            if 10.0 * p.log10() <= bleed_db {
                return i;
            }
            i += w;
        }
        k.tom_only.len()
    }

    fn run(k: &Kit, refs: bool) -> (Found, Vec<(u64, f32)>, Settings) {
        let s = Settings::of(0);
        let r = if refs {
            vec![k.snare_mic.clone()]
        } else {
            Vec::new()
        };
        let lv = levels(&k.mic, &r, SR, 0);
        let f = find(&lv, &k.mic, &s, &[]);
        let e = envelope(&f, &s, SR, k.mic.len() as u64);
        (f, e, s)
    }

    #[test]
    fn the_tom_hits_are_found_and_the_snare_bleed_is_not() {
        for refs in [false, true] {
            let k = kit();
            let (f, e, _) = run(&k, refs);
            let open: Vec<u64> = f
                .cands
                .iter()
                .filter(|c| c.open())
                .map(|c| c.attack)
                .collect();
            assert_eq!(open.len(), 3, "refs {refs}: {:?}", f.cands);
            for (a, h) in open.iter().zip(&k.hits) {
                let d = *a as i64 - *h as i64;
                // The attack within a fraction of a millisecond.
                assert!(d.abs() <= 24, "attack {a} vs {h}");
            }
            // Four points per hit at most.
            assert!(e.len() <= 12, "{e:?}");
            assert!(f.cands.len() > 6, "the snare bleed was seen as candidates");
        }
    }

    #[test]
    fn tails_are_kept_bleed_goes_and_nothing_clicks() {
        let k = kit();
        let (f, env, _) = run(&k, true);
        let tom = apply(&k.tom_only, &env);
        let out = apply(&k.mic, &env);
        let bleed = apply(&k.bleed, &env);
        let mut worst_tail = 0f64;
        for &h in &k.hits {
            // The tail down to where it meets the bleed: within 0.5 dB.
            let t = tail_meets_bleed(&k, h);
            let kept = db10(energy(&tom[h..t]), energy(&k.tom_only[h..t]));
            worst_tail = worst_tail.min(kept);
            assert!(kept > -0.5, "tail kept {kept:.2} dB");
        }
        // Between the hits (after each fade): the bleed is down >= 20 dB.
        let open: Vec<&Cand> = f.cands.iter().filter(|c| c.open()).collect();
        let mut worst_bleed = -200f64;
        for w in open.windows(2) {
            let a = w[0].end as usize;
            let b = w[1].attack as usize - SR as usize / 100;
            let d = db10(energy(&bleed[a..b]), energy(&k.bleed[a..b]));
            worst_bleed = worst_bleed.max(d);
            assert!(d < -20.0, "bleed between hits {d:.1} dB");
        }
        let a = open[2].end as usize;
        let d = db10(energy(&bleed[a..]), energy(&k.bleed[a..]));
        assert!(d < -20.0, "after the last hit {d:.1} dB");
        // Before the first hit.
        let b = k.hits[0] - SR as usize / 100;
        assert!(db10(energy(&bleed[..b]), energy(&k.bleed[..b])) < -20.0);
        // No click: no sample step bigger than the input's own steps.
        let step = |x: &[f32]| {
            x.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0f32, f32::max)
        };
        assert!(step(&out) <= step(&k.mic) * 1.01);
        // The envelope never jumps by more than 1 dB per sample outside
        // its 1 ms opening.
        for p in env.windows(2) {
            let (a, b) = (p[0], p[1]);
            let per = (b.1 - a.1).abs() / (b.0 - a.0).max(1) as f32;
            assert!(per < 1.0, "{a:?} {b:?}");
        }
        eprintln!(
            "CLEAN TOMS: tail kept within {worst_tail:+.2} dB, bleed between hits {worst_bleed:.1} dB, floor {:.1} dB",
            f.floor_db
        );
    }

    /// A plain gate (threshold -24 dBFS, above the bleed's peaks, 50 ms hold, 50 ms release)
    /// on the same mic cuts the tails while they are still above the
    /// bleed; CLEAN TOMS does not.
    #[test]
    fn a_gate_chops_the_tail_clean_toms_does_not() {
        let k = kit();
        let (_, env, _) = run(&k, false);
        let thr = 10f32.powf(-24.0 / 20.0);
        let (hold, rel) = (SR as usize / 20, SR as usize / 20);
        let mut g = vec![0f32; k.mic.len()];
        let mut since = usize::MAX;
        for (i, v) in k.mic.iter().enumerate() {
            if v.abs() >= thr {
                since = 0;
            } else if since != usize::MAX {
                since += 1;
            }
            g[i] = if since <= hold {
                1.0
            } else if since <= hold + rel {
                1.0 - (since - hold) as f32 / rel as f32
            } else {
                0.0
            };
        }
        let gated: Vec<f32> = k.tom_only.iter().zip(&g).map(|(a, b)| a * b).collect();
        let ours = apply(&k.tom_only, &env);
        let (mut gate_db, mut our_db) = (0f64, 0f64);
        let mut early_ms = 0f64;
        for &h in &k.hits {
            let t = tail_meets_bleed(&k, h);
            // The last third of the tail that is still above the bleed.
            let m = h + (t - h) * 2 / 3;
            gate_db = gate_db.min(db10(energy(&gated[m..t]), energy(&k.tom_only[m..t])));
            our_db = our_db.min(db10(energy(&ours[m..t]), energy(&k.tom_only[m..t])));
            // Where the gate is shut for good, before the tail meets the bleed.
            let shut = (h..t).rev().find(|&i| g[i] > 0.0).unwrap_or(h);
            early_ms = early_ms.max((t - shut) as f64 * 1000.0 / SR as f64);
        }
        eprintln!(
            "late tail: gate {gate_db:.1} dB (shut {early_ms:.0} ms before the tail meets the bleed), CLEAN TOMS {our_db:.2} dB"
        );
        assert!(gate_db < -6.0, "the gate keeps the tail ({gate_db:.1} dB)");
        assert!(our_db > -0.5, "CLEAN TOMS keeps it ({our_db:.2} dB)");
    }

    #[test]
    fn a_skipped_hit_stays_closed_and_a_bleed_mark_can_be_opened() {
        let k = kit();
        let s = Settings::of(0);
        let lv = levels(&k.mic, &[], SR, 0);
        let f0 = find(&lv, &k.mic, &s, &[]);
        let second = f0.cands.iter().filter(|c| c.open()).nth(1).unwrap().attack;
        let bleed = f0.cands.iter().find(|c| !c.open()).unwrap().attack;
        let f = find(&lv, &k.mic, &s, &[(second, false), (bleed + 10, true)]);
        assert_eq!(f.hits(), 3);
        assert!(!f.cands.iter().any(|c| c.attack == second && c.open()));
        assert!(f.cands.iter().any(|c| c.attack == bleed && c.open()));
        let e = envelope(&f, &s, SR, k.mic.len() as u64);
        assert!(env_at(&e, second + 2400) <= s.floor_db + 0.01);
    }

    #[test]
    fn sensitivity_and_the_name_guess() {
        let k = kit();
        let lv = levels(&k.mic, &[], SR, 0);
        let mut s = Settings::of(0);
        s.sens = 100.0;
        let more = find(&lv, &k.mic, &s, &[]).hits();
        s.sens = 0.0;
        let fewer = find(&lv, &k.mic, &s, &[]).hits();
        assert!(more >= 3 && fewer <= 3, "{more} {fewer}");
        assert_eq!(source_for("KICK IN"), 1);
        assert_eq!(source_for("Snare top"), 2);
        assert_eq!(source_for("FLOOR TOM"), 0);
        assert_eq!(source_for("VOC"), 0);
    }

    #[test]
    fn a_hit_at_the_very_start_opens_from_frame_zero() {
        let len = SR as usize * 2;
        let x = tom(len, 10, 0.7, 0.3);
        let s = Settings::of(0);
        let lv = levels(&x, &[], SR, 0);
        let f = find(&lv, &x, &s, &[]);
        let e = envelope(&f, &s, SR, len as u64);
        assert_eq!(e.first(), Some(&(0, 0.0)), "{e:?}");
    }

    /// A 3-minute clip with refs: the analysis time (reported).
    #[test]
    fn three_minutes_time() {
        let len = SR as usize * 180;
        let mut x = vec![0f32; len];
        let mut nz = Noise::new(3);
        for (i, v) in x.iter_mut().enumerate() {
            *v = 0.003 * nz.next()
                + if i % (SR as usize) < 4000 {
                    0.3 * nz.next()
                } else {
                    0.0
                };
        }
        let r = vec![x.clone()];
        let t = std::time::Instant::now();
        let lv = levels(&x, &r, SR, 0);
        let t1 = t.elapsed();
        let s = Settings::of(0);
        let f = find(&lv, &x, &s, &[]);
        let _ = envelope(&f, &s, SR, len as u64);
        eprintln!(
            "3 min + 1 reference: read {:?}, find + envelope {:?}",
            t1,
            t.elapsed() - t1
        );
    }
}

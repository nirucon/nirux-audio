//! The vocal tools of an audio clip's PROCESS menu (1.5.1): TAME ESSES,
//! TAME PLOSIVES, REMOVE CLICKS and CLEAN VOCAL, which runs them with
//! LOWER BREATHS and EVEN OUT VOCALS in one pass.
//!
//! The DSP is the plugins' own, shared rather than copied: the split-band
//! de-esser of NIRUVOC (`niruvoc::deess`), and NIRUREPAIR's de-plosive
//! (its STFT `Denoise` with the noise reduction off) and de-click
//! (`Restorer`). Here they run offline over a clip, so every hit is known
//! first: the dialog shows each one with its own amount and a hit can be
//! skipped. Outside the hits the audio is passed through bit for bit.
//!
//! [`run`] is deterministic: the dialog (for its marks) and the engine
//! (for the new take) call it on the same frames with the same settings
//! and find the same hits; a skipped hit is named by its kind and start.
//!
//! CLEAN VOCAL's order: clicks, plosives, breaths, esses, then the level.
//! Clicks and pops first, so neither the breath finder nor the de-esser
//! hears them; breaths before the esses, so a breath's hiss is not taken
//! for an S; EVEN OUT VOCALS last, on the cleaned voice.
use crate::audiotools as at;
use nirurepair::denoise::{self, Denoise, HOP, N};
use nirurepair::restore::{self, Restorer, AHEAD};
use niruvoc::deess::{DeEss, Times};
use serde::{Deserialize, Serialize};

/// What a hit is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Click,
    Plosive,
    Breath,
    Ess,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Click => "click",
            Kind::Plosive => "plosive",
            Kind::Breath => "breath",
            Kind::Ess => "S",
        }
    }
}

/// TAME ESSES: NIRUVOC's de-esser settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Esses {
    /// Where the S sits (Hz): the detector's high-pass and the shelf.
    pub freq: f32,
    /// The band level the reduction starts at (dBFS).
    pub thr: f32,
    /// The most it turns the band down (dB).
    pub range: f32,
}

impl Default for Esses {
    fn default() -> Self {
        // NIRUVOC's defaults.
        Esses {
            freq: 6500.0,
            thr: -30.0,
            range: 8.0,
        }
    }
}

/// LOWER BREATHS' settings (as its own dialog).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Breaths {
    pub db: f32,
    pub ramp_ms: f32,
    /// 0..1.
    pub sens: f32,
}

/// EVEN OUT VOCALS' settings (as its own dialog).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub target_db: f32,
    pub range_db: f32,
    pub speed_ms: f32,
}

/// A vocal tool: the steps that run (None: off) and the hits skipped.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VocalFx {
    /// REMOVE CLICKS amount, 0..100.
    #[serde(default)]
    pub clicks: Option<f32>,
    /// TAME PLOSIVES amount, 0..100.
    #[serde(default)]
    pub plosives: Option<f32>,
    #[serde(default)]
    pub breaths: Option<Breaths>,
    #[serde(default)]
    pub esses: Option<Esses>,
    #[serde(default)]
    pub level: Option<Level>,
    /// Hits left alone: (kind, the hit's first frame).
    #[serde(default)]
    pub skip: Vec<(Kind, u64)>,
}

impl VocalFx {
    /// Words for the take name and the status line.
    pub fn tag(&self) -> &'static str {
        let n = [
            self.clicks.is_some(),
            self.plosives.is_some(),
            self.breaths.is_some(),
            self.esses.is_some(),
            self.level.is_some(),
        ]
        .iter()
        .filter(|b| **b)
        .count();
        if n > 1 {
            "CLEAN"
        } else if self.esses.is_some() {
            "DEESS"
        } else if self.plosives.is_some() {
            "DEPOP"
        } else if self.clicks.is_some() {
            "DECLICK"
        } else if self.breaths.is_some() {
            "BREATHS"
        } else {
            "LEVEL"
        }
    }

    pub fn name(&self) -> &'static str {
        match self.tag() {
            "CLEAN" => "Clean vocal",
            "DEESS" => "Tame esses",
            "DEPOP" => "Tame plosives",
            "DECLICK" => "Remove clicks",
            "BREATHS" => "Lower breaths",
            _ => "Even out vocals",
        }
    }

    pub fn is_empty(&self) -> bool {
        self.clicks.is_none()
            && self.plosives.is_none()
            && self.breaths.is_none()
            && self.esses.is_none()
            && self.level.is_none()
    }

    /// Whether the hit `kind` at frames `a..b` is one the user skipped
    /// (named by its start, a little slack for a step before it that
    /// changed).
    fn skipped(&self, kind: Kind, a: u64, b: u64, slack: u64) -> bool {
        self.skip
            .iter()
            .any(|(k, f)| *k == kind && *f + slack >= a && *f <= b.max(a) + slack)
    }
}

/// One hit a step found (frames of the audio it ran on).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub kind: Kind,
    pub start: u64,
    pub end: u64,
    /// Its amount: the most it was turned down (dB, positive), a click's
    /// size (dBFS) or a breath's dip.
    pub db: f32,
    pub skip: bool,
}

/// The result of [`run`].
#[derive(Clone, Debug, Default)]
pub struct Done {
    pub chans: Vec<Vec<f32>>,
    pub hits: Vec<Hit>,
}

/// Run `fx` over `chans` (one or two channels of equal length) at `rate`.
pub fn run(chans: &[Vec<f32>], rate: u32, fx: &VocalFx, progress: &mut dyn FnMut(f32)) -> Done {
    let mut out: Vec<Vec<f32>> = chans.iter().take(2).cloned().collect();
    let mut hits = Vec::new();
    let n = out.first().map(|c| c.len()).unwrap_or(0);
    if n == 0 || rate == 0 {
        return Done { chans: out, hits };
    }
    let slack = (rate / 500).max(1) as u64;
    let steps = [
        fx.clicks.is_some(),
        fx.plosives.is_some(),
        fx.breaths.is_some(),
        fx.esses.is_some(),
        fx.level.is_some(),
    ];
    let total = steps.iter().filter(|b| **b).count().max(1) as f32;
    let mut done = 0.0;
    let mut tick = |p: &mut dyn FnMut(f32)| {
        done += 1.0;
        p(done / total);
    };
    if let Some(a) = fx.clicks {
        clicks(&mut out, rate, a, fx, slack, &mut hits);
        tick(progress);
    }
    if let Some(a) = fx.plosives {
        plosives(&mut out, rate, a, fx, slack, &mut hits);
        tick(progress);
    }
    if let Some(b) = fx.breaths {
        let f = at::analyze(&out, rate, &mut |_| {});
        let ramp = (b.ramp_ms.max(0.0) as f64 * rate as f64 / 1000.0).round() as u64;
        let mut keep = Vec::new();
        for (a, z) in at::breaths(&f, b.sens.clamp(0.0, 1.0)) {
            let skip = fx.skipped(Kind::Breath, a, z, slack);
            hits.push(Hit {
                kind: Kind::Breath,
                start: a,
                end: z,
                db: -b.db,
                skip,
            });
            if !skip {
                keep.push((a, z));
            }
        }
        if !keep.is_empty() {
            apply_env(&mut out, &at::dips(&[], &keep, b.db, ramp));
        }
        tick(progress);
    }
    if let Some(e) = fx.esses {
        esses(&mut out, rate, &e, fx, slack, &mut hits);
        tick(progress);
    }
    if let Some(l) = fx.level {
        let f = at::analyze(&out, rate, &mut |_| {});
        let env = at::ride(
            &f,
            &at::Ride {
                target_db: l.target_db,
                range_db: l.range_db,
                speed_ms: l.speed_ms,
            },
        );
        apply_env(&mut out, &env);
        tick(progress);
    }
    hits.sort_by_key(|h| (h.start, h.kind as u8));
    Done { chans: out, hits }
}

/// What a tool took away: `orig` minus `out` (LISTEN).
pub fn removed(orig: &[Vec<f32>], out: &[Vec<f32>]) -> Vec<Vec<f32>> {
    orig.iter()
        .zip(out)
        .map(|(a, b)| a.iter().zip(b).map(|(x, y)| x - y).collect())
        .collect()
}

/// A gain envelope (dB points) rendered into the audio.
fn apply_env(chans: &mut [Vec<f32>], env: &[(u64, f32)]) {
    if env.is_empty() {
        return;
    }
    for c in chans.iter_mut() {
        for (m, s) in c.iter_mut().enumerate() {
            let db = crate::model::env_at(env, m as u64);
            if db != 0.0 {
                *s *= 10f32.powf(db / 20.0);
            }
        }
    }
}

/// The stereo frame `m` (a mono clip twice).
#[inline]
fn frame(chans: &[Vec<f32>], m: usize) -> [f32; 2] {
    let l = chans[0][m];
    [l, chans.get(1).map(|c| c[m]).unwrap_or(l)]
}

// ------------------------------------------------------------------ esses

/// TAME ESSES: NIRUVOC's detector over the whole clip first (its 1 ms
/// look-ahead becomes an exact alignment), then its shelf driven by that
/// reduction, hit by hit.
fn esses(
    chans: &mut [Vec<f32>],
    rate: u32,
    e: &Esses,
    fx: &VocalFx,
    slack: u64,
    hits: &mut Vec<Hit>,
) {
    let sr = rate as f32;
    let n = chans[0].len();
    let freq = e.freq.clamp(2000.0, (0.45 * sr).min(16000.0));
    let t = Times::new(sr);
    let la = ((0.001 * sr).round() as usize).max(1);
    let mut d = DeEss::default();
    d.design(sr, freq);
    let mut red = vec![0.0f32; n];
    for (m, r) in red.iter_mut().enumerate() {
        let x = frame(chans, m);
        let hi = [d.high(0, x[0]), d.high(1, x[1])];
        d.detect(hi, x, e.thr, e.range, &t);
        *r = d.red;
    }
    // The reduction that sample m gets (as the plugin's look-ahead).
    let mut cur: Vec<f32> = (0..n).map(|m| red[(m + la).min(n - 1)]).collect();
    drop(red);
    // The hits: where it reduces at all (a gap under 10 ms joins two).
    const FLOOR: f32 = 0.05;
    let join = (rate / 100) as usize;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut m = 0;
    while m < n {
        if cur[m] > FLOOR {
            let a = m;
            while m < n && cur[m] > FLOOR {
                m += 1;
            }
            match spans.last_mut() {
                Some(l) if a - l.1 < join => l.1 = m,
                _ => spans.push((a, m)),
            }
        } else {
            m += 1;
        }
    }
    // Below the floor nothing is touched; a skipped hit neither.
    let mut keep = vec![false; n];
    for &(a, z) in &spans {
        let db = cur[a..z].iter().copied().fold(0.0f32, f32::max);
        let skip = fx.skipped(Kind::Ess, a as u64, z as u64, slack);
        hits.push(Hit {
            kind: Kind::Ess,
            start: a as u64,
            end: z as u64,
            db,
            skip,
        });
        if !skip {
            keep[a..z].iter_mut().for_each(|k| *k = true);
        }
    }
    for (c, k) in cur.iter_mut().zip(&keep) {
        if !*k || *c <= FLOOR {
            *c = 0.0;
        }
    }
    let mut s = DeEss::default();
    s.design(sr, freq);
    let stereo = chans.len() > 1;
    for (m, &r) in cur.iter().enumerate() {
        s.red = r;
        let sh = s.shelf();
        let x = frame(chans, m);
        let y = [s.tick(0, x[0], &sh), s.tick(1, x[1], &sh)];
        if r > 0.0 {
            chans[0][m] = y[0];
            if stereo {
                chans[1][m] = y[1];
            }
        }
    }
}

// ------------------------------------------------------------------ plosives

/// The plosive gain under which a frame is part of a pop (0.26 dB: the
/// end of the plugin's release, where the cut is too small to hear, is
/// left to the original).
const POP: f32 = 0.97;

/// TAME PLOSIVES: NIRUREPAIR's de-plosive (its STFT, the noise reduction
/// off) over the clip. The first pass finds the pops; a second pass with
/// the skipped ones held at no cut, when there are any. Only the pops'
/// frames take the STFT's output, the rest stays the original.
fn plosives(
    chans: &mut [Vec<f32>],
    rate: u32,
    amount: f32,
    fx: &VocalFx,
    slack: u64,
    hits: &mut Vec<Hit>,
) {
    let n = chans[0].len();
    let s = denoise::Settings {
        floor: 1.0,
        over: 1.0,
        smooth: 0.0,
        learning: false,
        plosive: amount.clamp(0.0, 100.0),
    };
    let (y, gains) = stft_pass(chans, rate, &s, &[]);
    // Frame j's window covers original frames [(j+1) HOP - 2N, (j+1) HOP - N).
    let win = |j: usize| -> (usize, usize) {
        let e = ((j + 1) * HOP) as i64 - N as i64;
        (
            (e - N as i64).clamp(0, n as i64) as usize,
            e.clamp(0, n as i64) as usize,
        )
    };
    let mut pops: Vec<(usize, usize)> = Vec::new(); // frame runs
    let mut j = 0;
    while j < gains.len() {
        if gains[j] < POP {
            let a = j;
            while j < gains.len() && gains[j] < POP {
                j += 1;
            }
            pops.push((a, j));
        } else {
            j += 1;
        }
    }
    let mut held = Vec::new();
    let mut spans = Vec::new();
    for &(a, z) in &pops {
        let (s0, _) = win(a);
        let (_, s1) = win(z - 1);
        if s1 <= s0 {
            continue;
        }
        let g = gains[a..z].iter().copied().fold(1.0f32, f32::min);
        let skip = fx.skipped(Kind::Plosive, s0 as u64, s1 as u64, slack);
        hits.push(Hit {
            kind: Kind::Plosive,
            start: s0 as u64,
            end: s1 as u64,
            db: -20.0 * g.max(1e-6).log10(),
            skip,
        });
        if skip {
            held.push((a, z));
        } else {
            spans.push((s0, s1));
        }
    }
    let y = if held.is_empty() {
        y
    } else {
        stft_pass(chans, rate, &s, &held).0
    };
    // Each pop takes the STFT's output, crossfaded in and out over 5 ms.
    let xf = (rate as usize / 200).max(1);
    for (c, yc) in chans.iter_mut().zip(&y) {
        for &(a, z) in &spans {
            for m in a..z {
                let w = ((m - a + 1) as f32 / xf as f32)
                    .min((z - m) as f32 / xf as f32)
                    .min(1.0);
                c[m] = if w >= 1.0 {
                    yc[m]
                } else {
                    c[m] + (yc[m] - c[m]) * w
                };
            }
        }
    }
}

/// One pass of NIRUREPAIR's STFT over `chans` (padded so every frame is
/// whole): the output aligned with the input and the de-plosive gain of
/// each frame. Frames in `held` (runs, end exclusive) get no cut.
fn stft_pass(
    chans: &[Vec<f32>],
    rate: u32,
    s: &denoise::Settings,
    held: &[(usize, usize)],
) -> (Vec<Vec<f32>>, Vec<f32>) {
    let n = chans[0].len();
    let mut d = Denoise::new(rate as f32);
    let len = n + 3 * N;
    let mut out = vec![Vec::with_capacity(n); chans.len()];
    let mut gains = Vec::with_capacity(len / HOP + 1);
    for i in 0..len {
        // Stream sample i is original frame i - N (zeros around).
        let m = i as i64 - N as i64;
        let x = if m >= 0 && (m as usize) < n {
            frame(chans, m as usize)
        } else {
            [0.0; 2]
        };
        let last = (i + 1) % HOP == 0;
        if last {
            let j = (i + 1) / HOP - 1;
            d.plosive_hold = held.iter().any(|(a, z)| j >= *a && j < *z).then_some(1.0);
        }
        let (y, _) = d.tick(x, s);
        if last {
            gains.push(d.plosive);
        }
        // The output is N samples late: original frame i - 2N.
        let o = i as i64 - 2 * N as i64;
        if o >= 0 && (o as usize) < n {
            for (c, oc) in out.iter_mut().enumerate() {
                oc.push(y[c]);
            }
        }
    }
    (out, gains)
}

// ------------------------------------------------------------------ clicks

/// REMOVE CLICKS: NIRUREPAIR's de-click per channel, every redrawn click
/// logged; a skipped click gets its original samples back.
fn clicks(
    chans: &mut [Vec<f32>],
    rate: u32,
    amount: f32,
    fx: &VocalFx,
    slack: u64,
    hits: &mut Vec<Hit>,
) {
    let n = chans[0].len();
    let s = restore::Settings::new(rate as f32, amount.clamp(1.0, 100.0), 0.0, false, 0.0);
    let mut runs: Vec<(u64, u64)> = Vec::new();
    let mut fixed: Vec<Vec<f32>> = Vec::new();
    // The detector's running level settles on an odd mirror of the
    // opening first, so the clip's first sample is not taken for a click.
    let pre = n.min(2048);
    for c in chans.iter() {
        let mut r = Restorer::new(rate as f32);
        r.log = Some(Vec::new());
        let mut y = Vec::with_capacity(n);
        for k in (1..=pre).rev() {
            let _ = r.push(2.0 * c[0] - c[k.min(n - 1)], &s);
        }
        for i in 0..n + AHEAD {
            let o = r.push(c.get(i).copied().unwrap_or(0.0), &s);
            if i >= AHEAD {
                y.push(o);
            }
        }
        // Back to clip frames; a repair in the mirror is dropped.
        for (a, e) in r.log.take().unwrap_or_default() {
            if a >= pre as u64 {
                runs.push((a - pre as u64, e - pre as u64));
            }
        }
        fixed.push(y);
    }
    runs.sort_unstable();
    // One hit for a click on both channels (within a millisecond).
    let near = (rate / 1000) as u64;
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for (a, e) in runs {
        let z = (e + 1).min(n as u64);
        if a >= z {
            continue;
        }
        match merged.last_mut() {
            Some(l) if a <= l.1 + near => l.1 = l.1.max(z),
            _ => merged.push((a, z)),
        }
    }
    // A click stands out of the sound around it; in dense hiss (an S) the
    // detector also fires on the hiss itself, and those are given back.
    let d2 = |c: &[f32], m: usize| -> f32 {
        if m == 0 || m + 1 >= c.len() {
            0.0
        } else {
            c[m + 1] - 2.0 * c[m] + c[m - 1]
        }
    };
    let around = (rate as usize / 200).max(8);
    for (a, z) in merged {
        let (ai, zi) = (a as usize, z as usize);
        let mut peak = 0.0f32;
        let (mut e, mut k) = (0.0f64, 0usize);
        for c in chans.iter() {
            for m in ai..zi {
                peak = peak.max(d2(c, m).abs());
            }
            for m in (ai.saturating_sub(around)..ai).chain(zi..(zi + around).min(n)) {
                e += (d2(c, m) as f64).powi(2);
                k += 1;
            }
        }
        let rms = (e / k.max(1) as f64).sqrt() as f32;
        if peak < 6.0 * rms {
            for (c, f) in chans.iter().zip(fixed.iter_mut()) {
                f[ai..zi].copy_from_slice(&c[ai..zi]);
            }
            continue;
        }
        let mut big = 0.0f32;
        for (c, f) in chans.iter().zip(&fixed) {
            for m in ai..zi {
                big = big.max((c[m] - f[m]).abs());
            }
        }
        let skip = fx.skipped(Kind::Click, a, z, slack);
        hits.push(Hit {
            kind: Kind::Click,
            start: a,
            end: z,
            db: 20.0 * big.max(1e-9).log10(),
            skip,
        });
        if skip {
            for (c, f) in chans.iter().zip(fixed.iter_mut()) {
                f[ai..zi].copy_from_slice(&c[ai..zi]);
            }
        }
    }
    for (c, f) in chans.iter_mut().zip(fixed) {
        *c = f;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::dsp::Shape;
    use niruvoc::filter::Biquad;

    const SR: u32 = 48_000;

    /// A reproducible white noise in -1..1.
    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed.max(1);
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32) * 2.0 - 1.0
            })
            .collect()
    }

    fn filtered(x: &[f32], shape: Shape, f: f32) -> Vec<f32> {
        let mut a = Biquad::default();
        let mut b = Biquad::default();
        a.design(shape, SR as f32, f, 0.541_2, 0.0);
        b.design(shape, SR as f32, f, 1.306_6, 0.0);
        x.iter().map(|v| b.tick(a.tick(*v))).collect()
    }

    fn sine(n: usize, f: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / SR as f32).sin())
            .collect()
    }

    fn rms_db(x: &[f32]) -> f32 {
        let e: f64 = x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64;
        10.0 * (e + 1e-30).log10() as f32
    }

    /// The amplitude of `f` in `x` (a Goertzel over the window), dB.
    fn tone_db(x: &[f32], f: f32) -> f32 {
        let w = std::f64::consts::TAU * f as f64 / SR as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, v) in x.iter().enumerate() {
            re += *v as f64 * (w * i as f64).cos();
            im += *v as f64 * (w * i as f64).sin();
        }
        let a = 2.0 * (re * re + im * im).sqrt() / x.len() as f64;
        20.0 * a.max(1e-12).log10() as f32
    }

    /// A vowel (a 220 Hz tone at -18 dBFS) with an S every half second:
    /// 6 kHz high-passed noise bursts of 80 ms at about -20 dBFS.
    fn ess_take() -> (Vec<f32>, Vec<(usize, usize)>) {
        let n = 3 * SR as usize;
        let mut x = sine(n, 220.0, 0.178);
        let hiss = filtered(&noise(n, 7), Shape::HighPass, 6000.0);
        let mut at = Vec::new();
        for k in 0..5 {
            let a = SR as usize / 4 + k * SR as usize / 2;
            let z = a + SR as usize * 80 / 1000;
            for i in a..z {
                // 5 ms edges.
                let e = ((i - a).min(z - 1 - i) as f32 / 240.0).min(1.0);
                x[i] += 0.35 * e * hiss[i];
            }
            at.push((a, z));
        }
        (x, at)
    }

    fn only(e: Esses) -> VocalFx {
        VocalFx {
            esses: Some(e),
            ..Default::default()
        }
    }

    #[test]
    fn tame_esses_turns_down_only_the_band_of_each_s() {
        let (x, at) = ess_take();
        let fx = only(Esses::default());
        let d = run(std::slice::from_ref(&x), SR, &fx, &mut |_| {});
        let y = &d.chans[0];
        let hits: Vec<&Hit> = d.hits.iter().filter(|h| h.kind == Kind::Ess).collect();
        assert_eq!(hits.len(), at.len(), "one hit per S: {hits:?}");
        for (h, (a, z)) in hits.iter().zip(&at) {
            assert!(
                h.start as usize <= a + 480 && h.end as usize >= z - 480,
                "{h:?}"
            );
            assert!(h.db > 3.0 && h.db <= 8.0 + 1e-3, "its own amount: {h:?}");
            // The S band went down by about the amount; the vowel under
            // it stayed within 0.2 dB.
            let (a, z) = (a + 480, z - 480);
            let band = |s: &[f32]| rms_db(&filtered(&s[a..z], Shape::HighPass, 5000.0));
            let cut = band(&x) - band(y);
            assert!(cut > 3.0, "S {a}: only {cut:.2} dB");
            let vowel = tone_db(&y[a..z], 220.0) - tone_db(&x[a..z], 220.0);
            println!(
                "ESS {a}: hit -{:.2} dB, S band cut {cut:.2} dB, vowel {vowel:+.3} dB",
                h.db
            );
            assert!(
                vowel.abs() < 0.2,
                "the vowel moved {vowel:.3} dB under the S"
            );
        }
        // Outside the hits the audio is untouched, bit for bit.
        let mut inside = vec![false; x.len()];
        for h in &d.hits {
            inside[h.start as usize..h.end as usize].fill(true);
        }
        let same = (0..x.len()).filter(|i| !inside[*i]).all(|i| x[i] == y[i]);
        assert!(same, "outside the hits nothing changes");
        let all = tone_db(y, 220.0) - tone_db(&x, 220.0);
        println!("ESS take: vowel {all:+.4} dB over the take, outside the hits bit-identical");
        assert!(all.abs() < 0.2, "the vowel over the take: {all:.3} dB");
    }

    #[test]
    fn a_skipped_s_is_left_alone_and_listen_is_what_went() {
        let (x, _) = ess_take();
        let first = run(
            std::slice::from_ref(&x),
            SR,
            &only(Esses::default()),
            &mut |_| {},
        );
        let h0 = first.hits[0];
        let mut fx = only(Esses::default());
        fx.skip.push((Kind::Ess, h0.start));
        let d = run(std::slice::from_ref(&x), SR, &fx, &mut |_| {});
        assert!(d.hits[0].skip && !d.hits[1].skip);
        let (a, z) = (h0.start as usize, h0.end as usize);
        assert_eq!(&d.chans[0][a..z], &x[a..z], "the skipped S as it was");
        let h1 = d.hits[1];
        let (a1, z1) = (h1.start as usize, h1.end as usize);
        assert_eq!(
            &d.chans[0][a1..z1],
            &first.chans[0][a1..z1],
            "the others as before"
        );
        // LISTEN: only what was taken away, nothing but S band.
        let gone = removed(std::slice::from_ref(&x), &d.chans);
        let g = &gone[0][a1..z1];
        assert!(rms_db(g) > -60.0, "something went");
        let low = rms_db(&filtered(g, Shape::LowPass, 1000.0));
        assert!(low < rms_db(g) - 20.0, "the removed sound is the S band");
        assert!(gone[0][a..z].iter().all(|v| *v == 0.0));
    }

    /// A vowel (a 440 Hz tone) with a P every second: a 60 Hz thump of
    /// 40 ms at about -6 dBFS.
    fn pop_take() -> (Vec<f32>, Vec<usize>) {
        let n = 4 * SR as usize;
        let mut x = sine(n, 440.0, 0.178);
        let mut at = Vec::new();
        for k in 0..3 {
            let a = SR as usize / 2 + k * SR as usize;
            let len = SR as usize * 40 / 1000;
            for i in 0..len {
                let t = i as f32 / SR as f32;
                let w = (std::f32::consts::PI * i as f32 / len as f32).sin();
                x[a + i] += 0.5 * w * (std::f32::consts::TAU * 60.0 * t).sin();
            }
            at.push(a);
        }
        (x, at)
    }

    #[test]
    fn tame_plosives_cuts_the_lows_of_each_pop_only() {
        let (x, at) = pop_take();
        let fx = VocalFx {
            plosives: Some(80.0),
            ..Default::default()
        };
        let d = run(&[x.clone(), x.clone()], SR, &fx, &mut |_| {});
        let hits: Vec<&Hit> = d.hits.iter().filter(|h| h.kind == Kind::Plosive).collect();
        assert_eq!(hits.len(), at.len(), "one hit per pop: {hits:?}");
        let y = &d.chans[0];
        for (h, a) in hits.iter().zip(&at) {
            let z = a + SR as usize * 40 / 1000;
            assert!(h.start as usize <= *a && h.end as usize >= z, "{h:?} {a}");
            let long = (h.end - h.start) as f32 / SR as f32;
            assert!(long < 0.35, "pop {a}: {long:.3} s");
            assert!(h.db > 3.0, "{h:?}");
            let low = |s: &[f32]| rms_db(&filtered(&s[*a..z], Shape::LowPass, 120.0));
            let cut = low(&x) - low(y);
            assert!(cut > 6.0, "pop {a}: only {cut:.2} dB");
            // The vowel through the pop: within 0.2 dB.
            let v = tone_db(&y[*a..z], 440.0) - tone_db(&x[*a..z], 440.0);
            println!(
                "POP {a}: hit -{:.2} dB, {:.0} ms long, lows (<120 Hz) cut {cut:.2} dB, vowel {v:+.3} dB",
                h.db,
                long * 1000.0
            );
            assert!(v.abs() < 0.2, "the vowel moved {v:.3} dB in the pop");
        }
        assert_eq!(d.chans[0], d.chans[1]);
        let mut inside = vec![false; x.len()];
        for h in &d.hits {
            inside[h.start as usize..h.end as usize].fill(true);
        }
        assert!((0..x.len()).filter(|i| !inside[*i]).all(|i| x[i] == y[i]));
        // Skipping the second pop keeps it and changes nothing else.
        let mut fx2 = fx.clone();
        fx2.skip.push((Kind::Plosive, hits[1].start));
        let e = run(&[x.clone(), x.clone()], SR, &fx2, &mut |_| {});
        let (a, z) = (hits[1].start as usize, hits[1].end as usize);
        assert_eq!(&e.chans[0][a..z], &x[a..z]);
        let (a0, z0) = (hits[0].start as usize, hits[0].end as usize);
        let diff = e.chans[0][a0..z0]
            .iter()
            .zip(&y[a0..z0])
            .map(|(p, q)| (p - q).abs())
            .fold(0.0f32, f32::max);
        assert!(diff < 1e-6, "the first pop as before: {diff}");
    }

    #[test]
    fn remove_clicks_redraws_each_click_and_skips_one() {
        let n = 2 * SR as usize;
        let clean = sine(n, 300.0, 0.178);
        let mut x = clean.clone();
        let at: Vec<usize> = (0..6).map(|k| 4_000 + k * 15_000).collect();
        for a in &at {
            x[*a] += 0.4;
            x[*a + 1] -= 0.25;
        }
        let fx = VocalFx {
            clicks: Some(60.0),
            ..Default::default()
        };
        let d = run(&[x.clone()], SR, &fx, &mut |_| {});
        let hits: Vec<&Hit> = d.hits.iter().filter(|h| h.kind == Kind::Click).collect();
        assert_eq!(hits.len(), at.len(), "{hits:?}");
        let y = &d.chans[0];
        for a in &at {
            let err = (a - 4..a + 6)
                .map(|i| (y[i] - clean[i]).abs())
                .fold(0.0f32, f32::max);
            println!(
                "CLICK {a}: error after {:.1} dBFS (click was +0.4/-0.25)",
                20.0 * err.max(1e-9).log10()
            );
            assert!(err < 0.02, "click {a}: {err}");
        }
        let v = tone_db(y, 300.0) - tone_db(&clean, 300.0);
        println!("CLICK take: tone {v:+.4} dB");
        assert!(v.abs() < 0.2, "{v}");
        // Dense hiss (an S) is not a click: nothing found, nothing changed.
        let hiss = filtered(&noise(SR as usize / 2, 3), Shape::HighPass, 6000.0);
        let mut s = sine(SR as usize / 2, 300.0, 0.178);
        for (a, b) in s.iter_mut().zip(&hiss) {
            *a += 0.35 * b;
        }
        let h = run(&[s.clone()], SR, &fx, &mut |_| {});
        assert!(h.hits.is_empty(), "{:?}", h.hits);
        assert_eq!(h.chans[0], s);
        let mut fx2 = fx.clone();
        fx2.skip.push((Kind::Click, hits[2].start));
        let e = run(&[x.clone()], SR, &fx2, &mut |_| {});
        assert_eq!(e.chans[0][at[2]], x[at[2]], "the skipped click stays");
        assert_eq!(e.chans[0][at[3]], y[at[3]]);
    }

    #[test]
    fn clean_vocal_runs_every_step_once_and_always_the_same() {
        let (mut x, _) = ess_take();
        let (p, _) = pop_take();
        for (a, b) in x.iter_mut().zip(&p) {
            *a += b - 0.178 * 0.0;
        }
        x[50_000] += 0.4;
        let fx = VocalFx {
            clicks: Some(50.0),
            plosives: Some(60.0),
            breaths: Some(Breaths {
                db: -10.0,
                ramp_ms: 15.0,
                sens: 0.5,
            }),
            esses: Some(Esses::default()),
            level: Some(Level {
                target_db: -18.0,
                range_db: 6.0,
                speed_ms: 300.0,
            }),
            skip: Vec::new(),
        };
        let mut steps = Vec::new();
        let a = run(&[x.clone()], SR, &fx, &mut |f| steps.push(f));
        let b = run(&[x.clone()], SR, &fx, &mut |_| {});
        assert_eq!(a.chans, b.chans, "deterministic");
        assert_eq!(a.hits, b.hits);
        assert_eq!(steps.len(), 5);
        assert!(a.hits.iter().any(|h| h.kind == Kind::Ess));
        assert!(a.hits.iter().any(|h| h.kind == Kind::Plosive));
        assert!(a.hits.iter().any(|h| h.kind == Kind::Click));
        assert!(a.hits.windows(2).all(|w| w[0].start <= w[1].start));
        assert_eq!(fx.tag(), "CLEAN");
    }

    /// How long CLEAN VOCAL takes on three minutes of stereo vocal
    /// (`cargo test --release -- --ignored vocal_time --nocapture`).
    #[test]
    #[ignore]
    fn vocal_time() {
        let (x, _) = ess_take();
        let (p, _) = pop_take();
        let n = 180 * SR as usize;
        let mut l = Vec::with_capacity(n);
        while l.len() < n {
            let k = l.len();
            l.push(x[k % x.len()] + p[k % p.len()] - 0.0);
        }
        let r = l.clone();
        for (name, fx) in [
            ("TAME ESSES", only(Esses::default())),
            (
                "TAME PLOSIVES",
                VocalFx {
                    plosives: Some(60.0),
                    ..Default::default()
                },
            ),
            (
                "REMOVE CLICKS",
                VocalFx {
                    clicks: Some(50.0),
                    ..Default::default()
                },
            ),
            (
                "CLEAN VOCAL",
                VocalFx {
                    clicks: Some(50.0),
                    plosives: Some(60.0),
                    breaths: Some(Breaths {
                        db: -10.0,
                        ramp_ms: 15.0,
                        sens: 0.5,
                    }),
                    esses: Some(Esses::default()),
                    level: Some(Level {
                        target_db: -18.0,
                        range_db: 6.0,
                        speed_ms: 300.0,
                    }),
                    skip: Vec::new(),
                },
            ),
        ] {
            let t = std::time::Instant::now();
            let d = run(&[l.clone(), r.clone()], SR, &fx, &mut |_| {});
            println!(
                "{name}: 3 min stereo in {:.2} s, {} hits",
                t.elapsed().as_secs_f64(),
                d.hits.len()
            );
        }
    }
}

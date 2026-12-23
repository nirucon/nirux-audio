//! Audio clip tools (1.4): the analysis behind STRIP SILENCE, SLICE AT
//! TRANSIENTS, LOWER BREATHS, EVEN OUT VOCALS and BEST TAKE. All of it
//! works on a clip's samples once (`analyze`, on a worker thread) and
//! then on the small feature lists, so the dialogs preview every change
//! of a setting at once. Nothing here touches the project: the results
//! are frame ranges and gain envelope points the dialogs turn into Ops.

/// Feature frames every `HOP_S` seconds.
pub const HOP_S: f64 = 0.005;

/// What a clip's audio looks like, frame by frame (`hop` samples each).
#[derive(Clone, Debug, Default)]
pub struct Feat {
    pub rate: u32,
    pub hop: usize,
    /// Samples in the clip.
    pub frames: u64,
    /// Level (RMS, dB) and peak (dB) of each frame.
    pub rms: Vec<f32>,
    pub peak: Vec<f32>,
    /// Onset strength (spectral flux of a short window, positive part).
    pub flux: Vec<f32>,
    /// Zero crossings per sample (noise and breaths are high).
    pub zcr: Vec<f32>,
    /// The share of the energy above about 3 kHz (0..1).
    pub hf: Vec<f32>,
    /// Pitch clarity 0..1 (YIN; 1: clearly periodic) and pitch in Hz
    /// (0: none) every `PITCH_EVERY` frames.
    pub clarity: Vec<f32>,
    pub pitch: Vec<f32>,
    /// Min/max of the mono sound per frame (the preview's waveform).
    pub lo: Vec<f32>,
    pub hi: Vec<f32>,
}

/// Pitch is measured every this many feature frames (40 ms).
pub const PITCH_EVERY: usize = 8;

fn db(x: f32) -> f32 {
    if x <= 1e-9 {
        -180.0
    } else {
        20.0 * x.log10()
    }
}

/// Measure `chans` (one or two channels) at `rate`. `progress` gets 0..1.
pub fn analyze(chans: &[Vec<f32>], rate: u32, progress: &mut dyn FnMut(f32)) -> Feat {
    let n = chans.first().map(|c| c.len()).unwrap_or(0);
    let hop = ((rate as f64 * HOP_S).round() as usize).max(16);
    let mono: Vec<f32> = (0..n)
        .map(|i| {
            let s: f32 = chans.iter().map(|c| c[i]).sum();
            let v = s / chans.len().max(1) as f32;
            if v.is_finite() {
                v
            } else {
                0.0
            }
        })
        .collect();
    let count = n.div_ceil(hop);
    let mut f = Feat {
        rate,
        hop,
        frames: n as u64,
        ..Default::default()
    };
    // A one-pole high pass near 3 kHz for the "hiss" share.
    let a = (-std::f32::consts::TAU * 3000.0 / rate.max(1) as f32).exp();
    let mut lp = 0.0f32;
    // Spectral flux from a 1024-point FFT every frame.
    let win = 1024usize.min(n.next_power_of_two().max(64));
    let fft = niruaudio::dsp::fft::Fft::new(win);
    let hann: Vec<f32> = (0..win)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / win as f32).cos())
        .collect();
    let mut buf = vec![niruaudio::dsp::fft::Complex::ZERO; win];
    let mut last = vec![0.0f32; win / 2];
    for k in 0..count {
        let s = k * hop;
        let e = (s + hop).min(n);
        let (mut sum, mut pk, mut z, mut hfe) = (0.0f64, 0.0f32, 0usize, 0.0f64);
        let (mut lo, mut hi) = (0.0f32, 0.0f32);
        for i in s..e {
            let x = mono[i];
            sum += (x * x) as f64;
            pk = pk.max(x.abs());
            if i > 0 && (mono[i - 1] < 0.0) != (x < 0.0) {
                z += 1;
            }
            lp = a * lp + (1.0 - a) * x;
            let h = x - lp;
            hfe += (h * h) as f64;
            lo = lo.min(x);
            hi = hi.max(x);
        }
        let len = (e - s).max(1) as f64;
        f.rms.push(db((sum / len).sqrt() as f32));
        f.peak.push(db(pk));
        f.zcr.push(z as f32 / len as f32);
        f.hf.push(if sum > 1e-12 {
            (hfe / sum).min(1.0) as f32
        } else {
            0.0
        });
        f.lo.push(lo);
        f.hi.push(hi);
        // Flux: the window centred on the frame.
        let c0 = (s + hop / 2) as i64 - (win / 2) as i64;
        for (j, b) in buf.iter_mut().enumerate() {
            let i = c0 + j as i64;
            let v = if i >= 0 && (i as usize) < n {
                mono[i as usize]
            } else {
                0.0
            };
            *b = niruaudio::dsp::fft::Complex::new(v * hann[j], 0.0);
        }
        fft.forward(&mut buf);
        let mut fl = 0.0f32;
        for (j, l) in last.iter_mut().enumerate() {
            let m = (1.0 + 100.0 * buf[j].norm_sqr().sqrt()).ln();
            fl += (m - *l).max(0.0);
            *l = m;
        }
        f.flux.push(fl);
        if k % PITCH_EVERY == 0 {
            let (p, c) = yin(&mono, s, rate);
            f.pitch.push(p);
            f.clarity.push(c);
        }
        if k % 256 == 0 {
            progress(k as f32 / count.max(1) as f32);
        }
    }
    progress(1.0);
    f
}

/// YIN on 40 ms from `at` (decimated to about 16 kHz): (Hz, clarity).
fn yin(x: &[f32], at: usize, rate: u32) -> (f32, f32) {
    let d = (rate / 16000).max(1) as usize;
    let r = rate as f32 / d as f32;
    let w = (0.025 * r) as usize;
    let tmax = (r / 70.0) as usize;
    let tmin = (r / 1000.0).max(2.0) as usize;
    if at + (w + tmax) * d >= x.len() || tmax <= tmin + 2 {
        return (0.0, 0.0);
    }
    let s: Vec<f32> = (0..w + tmax)
        .map(|i| {
            let b = at + i * d;
            x[b..b + d].iter().sum::<f32>() / d as f32
        })
        .collect();
    let energy: f32 = s[..w].iter().map(|v| v * v).sum();
    if energy < 1e-7 {
        return (0.0, 0.0);
    }
    let mut dt = vec![0.0f32; tmax + 1];
    for (tau, slot) in dt.iter_mut().enumerate().skip(1) {
        let mut acc = 0.0;
        for i in 0..w {
            let v = s[i] - s[i + tau];
            acc += v * v;
        }
        *slot = acc;
    }
    // Cumulative mean normalised difference.
    let mut run = 0.0;
    let mut cm = vec![1.0f32; tmax + 1];
    for tau in 1..=tmax {
        run += dt[tau];
        cm[tau] = if run > 0.0 {
            dt[tau] * tau as f32 / run
        } else {
            1.0
        };
    }
    let mut best = None;
    for tau in tmin..tmax {
        if cm[tau] < 0.15 {
            let mut t = tau;
            while t + 1 < tmax && cm[t + 1] < cm[t] {
                t += 1;
            }
            best = Some(t);
            break;
        }
    }
    let t = match best {
        Some(t) => t,
        None => {
            let (t, v) = (tmin..tmax)
                .map(|t| (t, cm[t]))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((0, 1.0));
            if v > 0.35 {
                return (0.0, (1.0 - v).max(0.0));
            }
            t
        }
    };
    // Parabolic refinement.
    let tf = if t > 0 && t < tmax {
        let (a, b, c) = (cm[t - 1], cm[t], cm[t + 1]);
        let den = a - 2.0 * b + c;
        if den.abs() > 1e-9 {
            t as f32 + 0.5 * (a - c) / den
        } else {
            t as f32
        }
    } else {
        t as f32
    };
    (r / tf.max(1.0), (1.0 - cm[t]).clamp(0.0, 1.0))
}

impl Feat {
    pub fn len(&self) -> usize {
        self.rms.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rms.is_empty()
    }
    /// The feature frame of sample `s`.
    pub fn at(&self, s: u64) -> usize {
        (s as usize / self.hop).min(self.len().saturating_sub(1))
    }
    /// Sample of feature frame `k`.
    pub fn sample(&self, k: usize) -> u64 {
        ((k * self.hop) as u64).min(self.frames)
    }
    fn ms(&self, ms: f32) -> usize {
        (ms as f64 / 1000.0 / HOP_S).round() as usize
    }
    /// The loudest RMS level of the clip (dB).
    pub fn top(&self) -> f32 {
        self.rms.iter().copied().fold(-180.0, f32::max)
    }
    /// The level of the quietest tenth of the frames (the noise floor).
    pub fn floor(&self) -> f32 {
        let mut v: Vec<f32> = self.rms.iter().copied().filter(|x| *x > -150.0).collect();
        if v.is_empty() {
            return -120.0;
        }
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 10]
    }
}

/// STRIP SILENCE's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    /// Sound is louder than this (peak, dBFS).
    pub threshold_db: f32,
    /// Silence shorter than this stays (ms).
    pub min_ms: f32,
    /// Kept before and after the sound (ms).
    pub pre_ms: f32,
    pub post_ms: f32,
}

impl Default for Strip {
    fn default() -> Self {
        Strip {
            threshold_db: -45.0,
            min_ms: 300.0,
            pre_ms: 30.0,
            post_ms: 120.0,
        }
    }
}

/// The parts of the clip to keep (sample ranges, in order).
pub fn strip(f: &Feat, s: &Strip) -> Vec<(u64, u64)> {
    let n = f.len();
    let loud: Vec<bool> = f.peak.iter().map(|p| *p >= s.threshold_db).collect();
    // Runs of sound.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut k = 0;
    while k < n {
        if loud[k] {
            let a = k;
            while k < n && loud[k] {
                k += 1;
            }
            runs.push((a, k));
        } else {
            k += 1;
        }
    }
    // Pad, then join across gaps shorter than the minimum silence.
    let (pre, post, min) = (f.ms(s.pre_ms), f.ms(s.post_ms), f.ms(s.min_ms));
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, b) in runs {
        let (a, b) = (a.saturating_sub(pre), (b + post).min(n));
        match out.last_mut() {
            Some(l) if a <= l.1 + min => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out.into_iter()
        .map(|(a, b)| (f.sample(a), f.sample(b).min(f.frames)))
        .filter(|(a, b)| b > a)
        .collect()
}

/// Onsets: frames where the flux jumps over its local median by a margin
/// the sensitivity (0..1) sets, at least `gap_ms` apart. Sample positions
/// a little before the jump (where the attack starts).
pub fn transients(f: &Feat, sensitivity: f32, gap_ms: f32) -> Vec<u64> {
    let n = f.len();
    if n < 4 {
        return Vec::new();
    }
    let sens = sensitivity.clamp(0.0, 1.0);
    let half = f.ms(60.0).max(2);
    let mean = f.flux.iter().sum::<f32>() / n as f32;
    let k_th = 0.4 + 3.0 * (1.0 - sens);
    let floor_db = f.top() - 20.0 - 30.0 * sens;
    let gap = f.ms(gap_ms).max(1);
    let mut out: Vec<usize> = Vec::new();
    for k in 1..n - 1 {
        let v = f.flux[k];
        if v < f.flux[k - 1] || v < f.flux[k + 1] {
            continue;
        }
        let (a, b) = (k.saturating_sub(half), (k + half).min(n));
        let mut w: Vec<f32> = f.flux[a..b].to_vec();
        w.sort_by(|x, y| x.total_cmp(y));
        let med = w[w.len() / 2];
        if v - med < k_th * mean.max(1e-6) {
            continue;
        }
        if f.peak[k.min(n - 1)].max(f.peak[(k + 1).min(n - 1)]) < floor_db {
            continue;
        }
        match out.last() {
            Some(&l) if k - l < gap => {
                if v > f.flux[l] {
                    *out.last_mut().unwrap() = k;
                }
            }
            _ => out.push(k),
        }
    }
    // The flux frame's window is centred on it: the attack starts about
    // half a window earlier; one frame back is safe.
    out.into_iter()
        .map(|k| f.sample(k.saturating_sub(1)))
        .filter(|s| *s > 0)
        .collect()
}

/// A breath: noisy (no pitch, much hiss), quieter than the singing near
/// it, between 120 ms and 1.2 s long. Sample ranges.
/// `sens` 0..1 (0.5: the default) finds fewer or more.
pub fn breaths(f: &Feat, sens: f32) -> Vec<(u64, u64)> {
    let s = sens.clamp(0.0, 1.0);
    let n = f.len();
    if n == 0 {
        return Vec::new();
    }
    let top = f.top();
    let floor = f.floor();
    // Above the room noise when the clip has quiet room to measure it.
    let gate = if floor < top - 45.0 {
        floor + 4.0
    } else {
        top - 50.0
    };
    let clar = |k: usize| f.clarity.get(k / PITCH_EVERY).copied().unwrap_or(0.0);
    let is = |k: usize| {
        let r = f.rms[k];
        r > gate
            && r < top - (14.0 - 8.0 * s)
            && clar(k) < 0.4 + 0.3 * s
            && (f.hf[k] > 0.35 - 0.2 * s || f.zcr[k] > 0.16 - 0.08 * s)
    };
    let (lo, hi) = (f.ms(120.0), f.ms(1200.0));
    let mut out = Vec::new();
    let mut k = 0;
    while k < n {
        if is(k) {
            let a = k;
            // Allow one-frame holes.
            while k < n && (is(k) || (k + 1 < n && is(k + 1))) {
                k += 1;
            }
            let len = k - a;
            if len >= lo && len <= hi {
                out.push((f.sample(a), f.sample(k)));
            }
        } else {
            k += 1;
        }
    }
    out
}

/// Envelope points that dip by `db` (negative) over each range, with
/// `ramp` samples to get there, added to the envelope `env` already has.
pub fn dips(env: &[(u64, f32)], ranges: &[(u64, u64)], db: f32, ramp: u64) -> Vec<(u64, f32)> {
    let mut pts: Vec<u64> = env.iter().map(|p| p.0).collect();
    for (a, b) in ranges {
        pts.extend([a.saturating_sub(ramp), *a, *b, b + ramp]);
    }
    pts.sort_unstable();
    pts.dedup();
    let dip = |x: u64| -> f32 {
        let mut d: f32 = 0.0;
        for (a, b) in ranges {
            let (s, e) = (a.saturating_sub(ramp), b + ramp);
            let g = if x >= *a && x <= *b {
                1.0
            } else if x >= s && x < *a {
                (x - s) as f32 / (*a - s).max(1) as f32
            } else if x > *b && x <= e {
                (e - x) as f32 / (e - b).max(1) as f32
            } else {
                0.0
            };
            d = d.max(g);
        }
        d * db
    };
    let mut out: Vec<(u64, f32)> = pts
        .into_iter()
        .map(|x| (x, crate::model::env_at(env, x) + dip(x)))
        .collect();
    thin(&mut out, 0.05);
    out
}

/// Drop points that lie on the line through their neighbours (within
/// `tol` dB).
pub fn thin(p: &mut Vec<(u64, f32)>, tol: f32) {
    if p.len() < 3 {
        return;
    }
    let mut out = vec![p[0]];
    for i in 1..p.len() - 1 {
        let a = *out.last().unwrap();
        let (b, c) = (p[i], p[i + 1]);
        let t = (b.0 - a.0) as f32 / (c.0 - a.0).max(1) as f32;
        let on = a.1 + (c.1 - a.1) * t;
        if (on - b.1).abs() > tol {
            out.push(b);
        }
    }
    out.push(p[p.len() - 1]);
    *p = out;
}

/// EVEN OUT VOCALS' settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ride {
    /// The level to ride toward (RMS dBFS).
    pub target_db: f32,
    /// At most this much up or down (dB).
    pub range_db: f32,
    /// How quickly it follows (ms of the level window).
    pub speed_ms: f32,
}

/// The level the singing mostly has (the median of the loud frames): the
/// default target.
pub fn singing_level(f: &Feat) -> f32 {
    let gate = f.top() - 30.0;
    let mut v: Vec<f32> = f.rms.iter().copied().filter(|r| *r > gate).collect();
    if v.is_empty() {
        return -18.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

/// A gain envelope that rides the level toward the target: points every
/// third of the window where the singing is (quiet gaps keep the gain of
/// the singing before them, so noise is not pulled up), thinned.
pub fn ride(f: &Feat, r: &Ride) -> Vec<(u64, f32)> {
    let n = f.len();
    if n == 0 {
        return Vec::new();
    }
    let w = f.ms(r.speed_ms).max(4);
    // Only the singing is ridden: decays, breaths and the room keep the
    // gain of the singing before them.
    let gate = (singing_level(f) - 12.0).max(f.top() - 30.0);
    let step = (w / 3).max(1);
    let mut out: Vec<(u64, f32)> = Vec::new();
    let mut g = 0.0f32;
    let mut k = 0;
    while k < n {
        let (a, b) = (k.saturating_sub(w / 2), (k + w / 2).min(n));
        let (mut e, mut c) = (0.0f64, 0usize);
        for r in &f.rms[a..b] {
            if *r > gate {
                e += 10f64.powf(*r as f64 / 10.0);
                c += 1;
            }
        }
        if c * 3 >= (b - a) {
            let lvl = (10.0 * (e / c as f64).log10()) as f32;
            let want = (r.target_db - lvl).clamp(-r.range_db, r.range_db);
            // Half way each step: no jumps between windows.
            g += (want - g) * 0.5;
        }
        out.push((f.sample(k), (g * 10.0).round() / 10.0));
        k += step;
    }
    thin(&mut out, 0.4);
    out
}

/// One phrase of a comp suggestion: its range (samples) and every take's
/// score (higher is better), the take chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct Phrase {
    pub start: u64,
    pub end: u64,
    pub scores: Vec<f32>,
    pub pick: usize,
}

/// Phrases of the takes (sound runs of their mix) with each take scored:
/// how much of the phrase it fills, how in tune it sings (cents from the
/// nearest semitone where it is pitched), no clipping, and how close its
/// level stays to the others'.
pub fn best_takes(takes: &[Feat]) -> Vec<Phrase> {
    let Some(first) = takes.first() else {
        return Vec::new();
    };
    let n = takes.iter().map(|t| t.len()).min().unwrap_or(0);
    if n == 0 {
        return Vec::new();
    }
    // The loudest of the takes per frame finds the phrases.
    let mut mix = first.clone();
    mix.rms.truncate(n);
    mix.peak.truncate(n);
    for t in &takes[1..] {
        for k in 0..n {
            mix.rms[k] = mix.rms[k].max(t.rms[k]);
            mix.peak[k] = mix.peak[k].max(t.peak[k]);
        }
    }
    let s = Strip {
        threshold_db: mix.top() - 30.0,
        min_ms: 350.0,
        pre_ms: 20.0,
        post_ms: 60.0,
    };
    let phrases = strip(&mix, &s);
    let levels: Vec<f32> = takes.iter().map(singing_level).collect();
    let mean_level = levels.iter().sum::<f32>() / levels.len() as f32;
    phrases
        .into_iter()
        .map(|(a, b)| {
            let (ka, kb) = (first.at(a), first.at(b).max(first.at(a) + 1));
            let scores: Vec<f32> = takes
                .iter()
                .zip(&levels)
                .map(|(t, lvl)| score(t, ka, kb.min(t.len()), *lvl, mean_level))
                .collect();
            let pick = scores
                .iter()
                .enumerate()
                .max_by(|x, y| x.1.total_cmp(y.1))
                .map(|x| x.0)
                .unwrap_or(0);
            Phrase {
                start: a,
                end: b,
                scores,
                pick,
            }
        })
        .collect()
}

fn score(t: &Feat, a: usize, b: usize, level: f32, mean_level: f32) -> f32 {
    if b <= a {
        return -100.0;
    }
    let gate = level - 18.0;
    let len = (b - a) as f32;
    let filled = t.rms[a..b].iter().filter(|r| **r > gate).count() as f32 / len;
    let clipped = t.peak[a..b].iter().filter(|p| **p > -0.1).count() as f32;
    let (mut cents, mut voiced) = (0.0f32, 0usize);
    for k in (a / PITCH_EVERY)..(b / PITCH_EVERY).min(t.pitch.len()) {
        let (p, c) = (t.pitch[k], t.clarity[k]);
        if p > 0.0 && c > 0.7 {
            let m = 69.0 + 12.0 * (p / 440.0).log2();
            cents += (m - m.round()).abs() * 100.0;
            voiced += 1;
        }
    }
    let tune = if voiced >= 3 {
        cents / voiced as f32
    } else {
        25.0
    };
    // 0..50 cents off: 0..-5; a missing phrase costs most.
    let mut s = 10.0 * filled - tune / 10.0 - clipped.min(20.0) * 0.5;
    s -= ((level - mean_level).abs() - 3.0).max(0.0) * 0.3;
    s
}

/// The comp (`Clip::comp`, offsets in samples) that plays each phrase's
/// pick, switching halfway between phrases.
pub fn comp_of(phrases: &[Phrase]) -> Vec<(f64, usize)> {
    let mut v: Vec<(f64, usize)> = Vec::new();
    for (i, p) in phrases.iter().enumerate() {
        let at = if i == 0 {
            0
        } else {
            (phrases[i - 1].end + p.start) / 2
        };
        v.push((at as f64, p.pick));
    }
    v
}

/// Clip `c` with the phrases' picks (frames from `a`, as `best_takes`
/// finds them in frames `a..b` of the takes) comped in between `a` and
/// `b` only: the switches fall halfway between phrases as in `comp_of`,
/// outside the range the clip plays what it played. Shared by BEST TAKE
/// on a selection; a whole-clip suggestion is `a = 0, b = frames`.
pub fn comp_in_range(
    c: &crate::model::Clip,
    phrases: &[Phrase],
    a: u64,
    b: u64,
) -> crate::model::Clip {
    let mut n = c.clone();
    let comp = comp_of(phrases);
    for (i, &(at, take)) in comp.iter().enumerate() {
        let from = a as f64 + at;
        let to = comp
            .get(i + 1)
            .map(|x| a as f64 + x.0)
            .unwrap_or(b as f64)
            .min(b as f64);
        if to > from {
            crate::comp::swipe(&mut n, from, to, take);
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48000;

    /// BEST TAKE on a selection comps only inside it.
    #[test]
    fn a_best_take_comp_in_a_range_leaves_the_rest() {
        use crate::model::{AudioTake, Clip, ClipData};
        let take = |src| AudioTake {
            file: "a.wav".into(),
            src,
        };
        let c = Clip {
            id: 1,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            data: ClipData::Audio {
                frames: 100_000,
                takes: vec![take(0), take(1), take(2)],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        };
        let ph = |start, end, pick| Phrase {
            start,
            end,
            scores: vec![0.0; 3],
            pick,
        };
        // Phrases at 0..10k (take 2) and 20k..30k (take 1) of 40k..80k.
        let n = comp_in_range(
            &c,
            &[ph(0, 10_000, 2), ph(20_000, 30_000, 1)],
            40_000,
            80_000,
        );
        assert_eq!(crate::comp::take_at(&n, 10_000.0), 0, "before the range");
        assert_eq!(crate::comp::take_at(&n, 45_000.0), 2);
        assert_eq!(crate::comp::take_at(&n, 65_000.0), 1);
        assert_eq!(crate::comp::take_at(&n, 90_000.0), 0, "after the range");
    }

    fn tone(hz: f32, secs: f32, amp: f32) -> Vec<f32> {
        (0..(secs * RATE as f32) as usize)
            .map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin())
            .collect()
    }
    fn noise(secs: f32, amp: f32, seed: u32) -> Vec<f32> {
        let mut s = seed.max(1);
        (0..(secs * RATE as f32) as usize)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                amp * ((s as f32 / u32::MAX as f32) * 2.0 - 1.0)
            })
            .collect()
    }
    fn silence(secs: f32) -> Vec<f32> {
        vec![0.0; (secs * RATE as f32) as usize]
    }
    fn feat(x: &[f32]) -> Feat {
        analyze(&[x.to_vec()], RATE, &mut |_| {})
    }

    #[test]
    fn strip_silence_keeps_the_sound_with_its_padding() {
        let mut x = silence(1.0);
        x.extend(tone(220.0, 1.0, 0.5));
        x.extend(silence(0.1)); // a short gap stays
        x.extend(tone(220.0, 0.5, 0.5));
        x.extend(silence(1.0));
        x.extend(tone(330.0, 0.5, 0.5));
        x.extend(silence(0.5));
        let f = feat(&x);
        let keep = strip(&f, &Strip::default());
        assert_eq!(keep.len(), 2, "{keep:?}");
        let s = |v: u64| v as f64 / RATE as f64;
        assert!((s(keep[0].0) - 0.97).abs() < 0.02, "{}", s(keep[0].0));
        assert!((s(keep[0].1) - 2.72).abs() < 0.02, "{}", s(keep[0].1));
        assert!((s(keep[1].0) - 3.57).abs() < 0.02);
        // Lower the threshold above the tone: nothing kept.
        let none = strip(
            &f,
            &Strip {
                threshold_db: 0.0,
                ..Strip::default()
            },
        );
        assert!(none.is_empty());
    }

    #[test]
    fn transients_are_found_at_the_hits() {
        let mut x = Vec::new();
        let hits = [0.25f32, 0.75, 1.25, 1.5, 2.0];
        let len = (2.5 * RATE as f32) as usize;
        x.resize(len, 0.0);
        for h in hits {
            let s = (h * RATE as f32) as usize;
            for i in 0..4800 {
                let e = (-(i as f32) / 600.0).exp();
                x[s + i] +=
                    0.8 * e * (std::f32::consts::TAU * 180.0 * i as f32 / RATE as f32).sin();
            }
        }
        let f = feat(&x);
        let t = transients(&f, 0.5, 50.0);
        assert_eq!(t.len(), hits.len(), "{t:?}");
        for (got, want) in t.iter().zip(hits) {
            let d = *got as f32 / RATE as f32 - want;
            assert!((-0.015..0.005).contains(&d), "{d}");
        }
        // Less sensitive never finds more.
        assert!(transients(&f, 0.0, 50.0).len() <= t.len());
    }

    #[test]
    fn breaths_between_sung_notes_are_found() {
        let mut x = tone(220.0, 1.0, 0.5);
        x.extend(noise(0.35, 0.03, 7));
        x.extend(tone(247.0, 1.0, 0.5));
        let f = feat(&x);
        let b = breaths(&f, 0.5);
        assert_eq!(b.len(), 1, "{b:?}");
        let (a, e) = (b[0].0 as f32 / RATE as f32, b[0].1 as f32 / RATE as f32);
        assert!(a > 0.95 && a < 1.08 && e > 1.25 && e < 1.4, "{a} {e}");
        // Dipped by 8 dB inside, untouched in the notes.
        let env = dips(&[], &b, -8.0, 480);
        assert!((crate::model::env_at(&env, (1.15 * RATE as f32) as u64) + 8.0).abs() < 0.01);
        assert_eq!(crate::model::env_at(&env, (0.5 * RATE as f32) as u64), 0.0);
        assert_eq!(crate::model::env_at(&env, (2.0 * RATE as f32) as u64), 0.0);
    }

    #[test]
    fn riding_brings_quiet_and_loud_lines_together() {
        let mut x = tone(220.0, 1.0, 0.5);
        x.extend(tone(220.0, 1.0, 0.125)); // 12 dB quieter
        let f = feat(&x);
        let target = singing_level(&f);
        let env = ride(
            &f,
            &Ride {
                target_db: -15.0,
                range_db: 12.0,
                speed_ms: 200.0,
            },
        );
        let at = |s: f32| crate::model::env_at(&env, (s * RATE as f32) as u64);
        // Loud line: -9 dB RMS (0.5 amp sine) -> about -6; quiet: about +6.
        assert!((at(0.5) + 6.0).abs() < 1.0, "{}", at(0.5));
        assert!((at(1.5) - 6.0).abs() < 1.0, "{}", at(1.5));
        assert!(target < -8.0 && target > -22.0);
        // The range limits it.
        let env = ride(
            &f,
            &Ride {
                target_db: -15.0,
                range_db: 3.0,
                speed_ms: 200.0,
            },
        );
        assert!(env.iter().all(|p| p.1.abs() <= 3.0 + 1e-6));
    }

    #[test]
    fn the_best_take_is_the_one_in_tune_and_complete() {
        // Two phrases; take 0 sings phrase 1 in tune and misses phrase 2,
        // take 1 is 40 cents flat in phrase 1 and sings phrase 2.
        let a4 = 440.0f32;
        let flat = a4 * 2f32.powf(-0.4 / 12.0);
        let mut t0 = tone(a4, 1.0, 0.4);
        t0.extend(silence(1.0));
        t0.extend(silence(1.0));
        let mut t1 = tone(flat, 1.0, 0.4);
        t1.extend(silence(1.0));
        t1.extend(tone(a4, 1.0, 0.4));
        let p = best_takes(&[feat(&t0), feat(&t1)]);
        assert_eq!(p.len(), 2, "{p:?}");
        assert_eq!((p[0].pick, p[1].pick), (0, 1), "{p:?}");
        let c = comp_of(&p);
        assert_eq!(c[0], (0.0, 0));
        assert_eq!(c[1].1, 1);
        assert!(c[1].0 > RATE as f64 && c[1].0 < 2.0 * RATE as f64);
    }

    #[test]
    fn envelope_cuts_and_moves_keep_the_sound_in_place() {
        use crate::model::{env_at, shift_env, split_env};
        let env = vec![(100u64, 0.0f32), (300, -12.0)];
        let (l, r) = split_env(&env, 200);
        assert_eq!(env_at(&l, 150), env_at(&env, 150));
        assert_eq!(env_at(&r, 50), env_at(&env, 250));
        assert_eq!(env_at(&r, 0), -6.0);
        let mut s = env.clone();
        shift_env(&mut s, 150);
        assert_eq!(env_at(&s, 0), env_at(&env, 150));
        assert_eq!(env_at(&s, 100), env_at(&env, 250));
        let mut g = env.clone();
        shift_env(&mut g, -50);
        assert_eq!(env_at(&g, 200), env_at(&env, 150));
    }
}

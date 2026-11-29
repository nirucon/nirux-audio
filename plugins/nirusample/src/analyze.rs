//! Analysis for the editor: the root note, the tempo of a loop, the
//! integrated loudness (BS.1770), loop points with a matching seam, a
//! baked loop crossfade, zero crossings and auto-trim bounds. All of it
//! runs offline on whole recordings.
use crate::audio::Audio;
use niruaudio::dsp::db_to_gain;
use niruaudio::dsp::fft::{hann, Complex, Fft};

/// A detected root note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pitch {
    pub hz: f32,
    /// The nearest MIDI note.
    pub midi: u8,
    /// How far `hz` lies from that note (-50..50).
    pub cents: f32,
    /// 0..1: the share of the loud part that is steady at this pitch,
    /// times its periodicity.
    pub confidence: f32,
}

impl Pitch {
    pub fn from_hz(hz: f32, confidence: f32) -> Pitch {
        let m = 69.0 + 12.0 * (hz / 440.0).log2();
        let midi = m.round().clamp(0.0, 127.0);
        Pitch {
            hz,
            midi: midi as u8,
            cents: ((m - midi) * 100.0).clamp(-50.0, 50.0),
            confidence,
        }
    }
}

/// The lowest and highest fundamental the pitch detector looks for.
pub const PITCH_MIN_HZ: f32 = 30.0;
pub const PITCH_MAX_HZ: f32 = 4200.0;
/// The YIN threshold (cumulative mean normalised difference).
const YIN_THR: f32 = 0.15;
/// Frames with a dip above this are not periodic.
const YIN_VOICED: f32 = 0.2;

/// YIN on one frame, the difference function computed with an FFT
/// correlation. Returns (period in samples, the normalised dip there).
struct Yin {
    w: usize,
    tmin: usize,
    tmax: usize,
    fft: Fft,
    a: Vec<Complex>,
    b: Vec<Complex>,
    pre: Vec<f64>,
    d: Vec<f32>,
    c: Vec<f32>,
}

impl Yin {
    fn new(w: usize, tmin: usize, tmax: usize) -> Yin {
        let n = (w + tmax).next_power_of_two();
        Yin {
            w,
            tmin,
            tmax,
            fft: Fft::new(n),
            a: vec![Complex::ZERO; n],
            b: vec![Complex::ZERO; n],
            pre: vec![0.0; w + tmax + 1],
            d: vec![0.0; tmax + 2],
            c: vec![1.0; tmax + 2],
        }
    }

    /// `x` holds `w + tmax` samples.
    fn run(&mut self, x: &[f32]) -> (f32, f32) {
        let (w, tmin, tmax) = (self.w, self.tmin, self.tmax);
        let span = w + tmax;
        for (i, (a, b)) in self.a.iter_mut().zip(self.b.iter_mut()).enumerate() {
            *a = Complex::new(if i < w { x[i] } else { 0.0 }, 0.0);
            *b = Complex::new(if i < span { x[i] } else { 0.0 }, 0.0);
        }
        self.fft.forward(&mut self.a);
        self.fft.forward(&mut self.b);
        for (a, b) in self.a.iter_mut().zip(&self.b) {
            *a = a.conj().mul(*b);
        }
        self.fft.inverse(&mut self.a);
        self.pre[0] = 0.0;
        for i in 0..span {
            self.pre[i + 1] = self.pre[i] + (x[i] as f64) * (x[i] as f64);
        }
        let e0 = self.pre[w];
        self.d[0] = 0.0;
        self.c[0] = 1.0;
        let mut run = 0.0f64;
        for tau in 1..=tmax {
            let et = self.pre[tau + w] - self.pre[tau];
            let d = (e0 + et - 2.0 * self.a[tau].re as f64).max(0.0);
            self.d[tau] = d as f32;
            run += d;
            self.c[tau] = if run > 1e-20 {
                (d * tau as f64 / run) as f32
            } else {
                1.0
            };
        }
        let c = &self.c;
        let local_min = |mut t: usize| {
            while t < tmax && c[t + 1] < c[t] {
                t += 1;
            }
            t
        };
        let mut best = match c[tmin..=tmax].iter().position(|&v| v < YIN_THR) {
            Some(k) => local_min(tmin + k),
            None => (tmin..=tmax).fold(tmin, |b, t| if c[t] < c[b] { t } else { b }),
        };
        // Octave protection: a much deeper dip at twice the lag means the
        // first dip was the second harmonic.
        let twice = best * 2;
        if twice + 2 <= tmax {
            let t2 =
                (twice - 2..=twice + 2).fold(twice - 2, |b, t| if c[t] < c[b] { t } else { b });
            if c[best] > 0.1 && c[t2] < 0.5 * c[best] {
                best = t2;
            }
        }
        let dip = c[best];
        // Parabolic interpolation on the raw difference.
        let mut tf = best as f32;
        if best > 1 && best < tmax {
            let (a, b, cc) = (self.d[best - 1], self.d[best], self.d[best + 1]);
            let den = a - 2.0 * b + cc;
            if den > 1e-12 {
                tf += (0.5 * (a - cc) / den).clamp(-0.5, 0.5);
            }
        }
        (tf, dip)
    }
}

/// The root note. YIN (30 Hz to 4.2 kHz, octave protected) over up to 300
/// frames spread over the recording; the frames within 20 dB of the
/// loudest one that are periodic vote, weighted by level and clarity, and
/// the pitch is the median of the frames within half a semitone of the
/// winning one (the steady part, not the attack or a glide). None for
/// noise, drums and silence.
pub fn detect_pitch(a: &Audio) -> Option<Pitch> {
    let rate = a.rate;
    if !(rate.is_finite() && rate >= 4000.0) {
        return None;
    }
    let m = a.mono();
    let n = m.len();
    let fmax = PITCH_MAX_HZ.min(rate * 0.25);
    // Short input: raise the lowest pitch so a frame fits.
    let tmax = ((rate / PITCH_MIN_HZ).ceil() as usize + 2).min((n / 2).saturating_sub(1));
    let tmin = ((rate / fmax).floor() as usize).max(2);
    if tmax < tmin + 8 {
        return None;
    }
    let w = tmax;
    let span = w + tmax;
    let room = n - span;
    let hop0 = ((0.01 * rate) as usize).max(1);
    let count = (room / hop0 + 1).min(300);
    let hop = if count > 1 { room / (count - 1) } else { 0 };
    let mut pre = vec![0.0f64; n + 1];
    for i in 0..n {
        let v = if m[i].is_finite() { m[i] } else { 0.0 };
        pre[i + 1] = pre[i] + (v as f64) * (v as f64);
    }
    let frame_rms = |s: usize| ((pre[s + span] - pre[s]) / span as f64).sqrt() as f32;
    let starts: Vec<usize> = (0..count).map(|j| j * hop).collect();
    let peak = starts.iter().fold(0.0f32, |p, s| p.max(frame_rms(*s)));
    if !peak.is_finite() || peak <= 1e-4 {
        return None;
    }
    let mut yin = Yin::new(w, tmin, tmax);
    // (midi pitch, period, weight)
    let mut voiced: Vec<(f32, f32, f32)> = Vec::new();
    let mut loud = 0.0f32;
    for &s in &starts {
        let r = frame_rms(s);
        if r < 0.1 * peak {
            continue;
        }
        loud += r;
        let (period, dip) = yin.run(&m[s..s + span]);
        if dip < YIN_VOICED && period > 0.0 {
            let hz = rate / period;
            if hz >= PITCH_MIN_HZ * 0.97 && hz <= fmax * 1.03 {
                let midi = 69.0 + 12.0 * (hz / 440.0).log2();
                voiced.push((midi, period, r * (1.0 - dip)));
            }
        }
    }
    if voiced.len() < 2 || loud <= 0.0 {
        return None;
    }
    // The mode: the frame with the most weight within half a semitone.
    let near = |x: f32, y: f32| (x - y).abs() < 0.5;
    let mode = voiced
        .iter()
        .map(|v| {
            let wsum: f32 = voiced.iter().filter(|u| near(u.0, v.0)).map(|u| u.2).sum();
            (v.0, wsum)
        })
        .fold((0.0f32, -1.0f32), |b, v| if v.1 > b.1 { v } else { b });
    let mut periods: Vec<f32> = voiced
        .iter()
        .filter(|u| near(u.0, mode.0))
        .map(|u| u.1)
        .collect();
    if periods.len() < 2 {
        return None;
    }
    let mid = periods.len() / 2;
    periods.select_nth_unstable_by(mid, |x, y| x.total_cmp(y));
    let period = periods[mid];
    let confidence = (mode.1 / loud).clamp(0.0, 1.0);
    if confidence < 0.2 {
        return None;
    }
    let hz = rate / period;
    if !hz.is_finite() {
        return None;
    }
    Some(Pitch::from_hz(hz, confidence))
}

/// A detected tempo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tempo {
    pub bpm: f32,
    /// Beats in the whole input when it is a loop (a whole number,
    /// preferring 4, 8, 16 and 32), 0 otherwise.
    pub beats: u32,
    /// 0..1: how strongly the onsets repeat at this tempo.
    pub confidence: f32,
}

/// The onset strength envelope: spectral flux of log-compressed
/// magnitudes (frames of about 21 ms every 5 ms), its slow mean removed,
/// lightly smoothed. Returns it and its hop in seconds.
pub fn onset_envelope(m: &[f32], rate: f32) -> (Vec<f32>, f32) {
    let hop = ((rate * 0.005).round() as usize).max(1);
    let nfft = ((rate * 0.02) as usize).next_power_of_two().max(64);
    let frames = m.len() / hop;
    if frames < 8 {
        return (Vec::new(), hop as f32 / rate);
    }
    let peak = m.iter().fold(
        0.0f32,
        |p, v| if v.is_finite() { p.max(v.abs()) } else { p },
    );
    if !peak.is_finite() || peak <= 1e-6 {
        return (vec![0.0; frames], hop as f32 / rate);
    }
    let scale = 4.0 / (nfft as f32 * peak);
    let fft = Fft::new(nfft);
    let win = hann(nfft);
    let bins = nfft / 2;
    let mut buf = vec![Complex::ZERO; nfft];
    let mut prev = vec![0.0f32; bins];
    let mut flux = vec![0.0f32; frames];
    for (f, fl) in flux.iter_mut().enumerate() {
        let start = (f * hop) as isize - (nfft / 2) as isize;
        for (i, b) in buf.iter_mut().enumerate() {
            let t = start + i as isize;
            let v = if t >= 0 && (t as usize) < m.len() {
                m[t as usize]
            } else {
                0.0
            };
            *b = Complex::new(if v.is_finite() { v * win[i] } else { 0.0 }, 0.0);
        }
        fft.forward(&mut buf);
        let mut s = 0.0f32;
        for k in 1..bins {
            let l = (1.0 + 100.0 * buf[k].norm_sqr().sqrt() * scale).ln();
            if f > 0 {
                s += (l - prev[k]).max(0.0);
            }
            prev[k] = l;
        }
        *fl = s;
    }
    // Remove the mean over about half a second.
    let r = 50usize;
    let mut pre = vec![0.0f64; frames + 1];
    for i in 0..frames {
        pre[i + 1] = pre[i] + flux[i] as f64;
    }
    let hi: Vec<f32> = (0..frames)
        .map(|i| {
            let a = i.saturating_sub(r);
            let b = (i + r + 1).min(frames);
            let mean = (pre[b] - pre[a]) / (b - a) as f64;
            (flux[i] - mean as f32).max(0.0)
        })
        .collect();
    let k = [1.0f32, 2.0, 3.0, 2.0, 1.0];
    let env = (0..frames)
        .map(|i| {
            let mut s = 0.0;
            for (j, kj) in k.iter().enumerate() {
                let t = i as isize + j as isize - 2;
                if t >= 0 && (t as usize) < frames {
                    s += kj * hi[t as usize];
                }
            }
            s / 9.0
        })
        .collect();
    (env, hop as f32 / rate)
}

/// Tempo of a loop or rhythmic recording. The onset envelope's
/// autocorrelation is scored with a comb (lags L, 2L, 3L and 4L weighted
/// 1, 1/2, 1/3, 1/4) over 60..200 BPM; the period is refined from the
/// autocorrelation peaks at its multiples and folded into 70..180 BPM.
/// When the length is close to a whole number of beats (4, 8, 16 or 32
/// within 3 % and half a beat, another count up to 64 within 1.5 % and a
/// tenth of a beat), it is a loop: the tempo is snapped so the beats fit
/// exactly. None when there is no clear pulse.
pub fn detect_tempo(a: &Audio) -> Option<Tempo> {
    let rate = a.rate;
    if !(rate.is_finite() && rate >= 1000.0) || (a.len() as f32) < rate {
        return None;
    }
    let (env, hop_s) = onset_envelope(&a.mono(), rate);
    let frames = env.len();
    let lag_of = |bpm: f32| 60.0 / (bpm * hop_s);
    let lmax = lag_of(60.0);
    let hi = ((4.0 * lmax).ceil() as usize + 2).min(frames.saturating_sub(1));
    if frames < 16 || hi < 4 {
        return None;
    }
    let ac: Vec<f32> = (0..=hi)
        .map(|l| {
            let mut s = 0.0f64;
            for i in l..frames {
                s += env[i] as f64 * env[i - l] as f64;
            }
            s as f32
        })
        .collect();
    if !ac[0].is_finite() || ac[0] <= 1e-12 {
        return None;
    }
    let at = |x: f32| -> f32 {
        if x < 0.0 || x >= hi as f32 {
            return 0.0;
        }
        let i = x.floor() as usize;
        let t = x - i as f32;
        ac[i] * (1.0 - t) + ac[(i + 1).min(hi)] * t
    };
    let weights = [1.0f32, 0.5, 1.0 / 3.0, 0.25];
    let score = |l: f32| -> f32 {
        weights
            .iter()
            .enumerate()
            .map(|(k, w)| w * at(l * (k + 1) as f32))
            .sum()
    };
    let mut best = (0.0f32, f32::MIN);
    let mut bpm = 60.0f32;
    while bpm <= 200.0 {
        let s = score(lag_of(bpm));
        if s > best.1 {
            best = (bpm, s);
        }
        bpm += 0.2;
    }
    let wsum: f32 = weights.iter().sum();
    let confidence = (best.1 / (ac[0] * wsum)).clamp(0.0, 1.0);
    if confidence < 0.15 {
        return None;
    }
    // Refine: the peaks at the multiples of the lag, fitted through zero.
    let l0 = lag_of(best.0);
    let (mut num, mut den) = (0.0f64, 0.0f64);
    let mut k = 1usize;
    while k <= 16 && (k as f32 * l0) <= 0.6 * frames as f32 && (k as f32 * l0) + 2.0 < hi as f32 {
        let c = k as f32 * l0;
        let r = (0.1 * l0).max(1.0);
        let lo = ((c - r).floor().max(1.0)) as usize;
        let up = ((c + r).ceil() as usize).min(hi - 1);
        let mut p = lo;
        for i in lo..=up {
            if ac[i] > ac[p] {
                p = i;
            }
        }
        if p > lo && p < up {
            let (y0, y1, y2) = (ac[p - 1], ac[p], ac[p + 1]);
            let d = y0 - 2.0 * y1 + y2;
            let off = if d < 0.0 {
                (0.5 * (y0 - y2) / d).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            let kf = k as f64;
            num += kf * (p as f64 + off as f64);
            den += kf * kf;
        }
        k += 1;
    }
    let lag = if den > 0.0 { (num / den) as f32 } else { l0 };
    let mut bpm = 60.0 / (lag * hop_s);
    if !bpm.is_finite() {
        return None;
    }
    while bpm < 70.0 {
        bpm *= 2.0;
    }
    while bpm > 180.0 {
        bpm *= 0.5;
    }
    // A loop: a whole number of beats.
    let secs = a.len() as f32 / rate;
    let beats_f = secs * bpm / 60.0;
    let mut beats = 0u32;
    for p in [4u32, 8, 16, 32] {
        let d = (beats_f - p as f32).abs();
        if d < 0.03 * p as f32 && d < 0.5 {
            beats = p;
        }
    }
    if beats == 0 {
        let r = beats_f.round();
        let d = (beats_f - r).abs();
        if (2.0..=64.0).contains(&r) && d < 0.015 * r && d < 0.1 {
            beats = r as u32;
        }
    }
    if beats > 0 {
        bpm = beats as f32 * 60.0 / secs;
    }
    Some(Tempo {
        bpm,
        beats,
        confidence,
    })
}

/// The K-weighting of BS.1770 for a rate: the high shelf (stage 1) and
/// the high pass (stage 2), as (b0, b1, b2, a1, a2). At 48 kHz these are
/// the coefficients printed in the recommendation.
fn k_weighting(rate: f64) -> [[f64; 5]; 2] {
    use std::f64::consts::PI;
    let (g, f0, q) = (3.999843853973347, 1681.974450955533, 0.7071752369554196);
    let k = (PI * f0 / rate).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = [
        (vh + vb * k / q + k * k) / a0,
        2.0 * (k * k - vh) / a0,
        (vh - vb * k / q + k * k) / a0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / q + k * k) / a0,
    ];
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (PI * f0 / rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = [
        1.0,
        -2.0,
        1.0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / q + k * k) / a0,
    ];
    [shelf, hp]
}

/// Integrated loudness in LUFS (ITU-R BS.1770-4): K-weighting, 400 ms
/// blocks with 75 % overlap, the -70 LUFS absolute and -10 LU relative
/// gates. Both channels of stereo weigh 1; mono is one channel (a 997 Hz
/// sine at 0 dBFS reads -3.01 LUFS mono and 0 LUFS on both channels).
/// Input shorter than one block is measured as one block.
/// `f32::NEG_INFINITY` for silence.
pub fn loudness_lufs(a: &Audio) -> f32 {
    let n = a.len();
    let rate = a.rate as f64;
    if n == 0 || !(rate.is_finite() && rate >= 1000.0) {
        return f32::NEG_INFINITY;
    }
    let kw = k_weighting(rate);
    let seg = ((0.1 * rate).round() as usize).max(1);
    let nseg = n / seg;
    let mut sums = vec![0.0f64; nseg.max(1)];
    let mut all = 0.0f64;
    for ch in &a.ch {
        let mut z = [[0.0f64; 2]; 2];
        for (i, x) in ch.iter().enumerate() {
            let mut v = if x.is_finite() { *x as f64 } else { 0.0 };
            for (st, c) in z.iter_mut().zip(&kw) {
                let y = c[0] * v + st[0];
                st[0] = c[1] * v - c[3] * y + st[1];
                st[1] = c[2] * v - c[4] * y;
                v = y;
            }
            let e = v * v;
            all += e;
            if i / seg < nseg {
                sums[i / seg] += e;
            }
        }
    }
    let lufs = |p: f64| -0.691 + 10.0 * p.log10();
    let blocks: Vec<f64> = if nseg < 4 {
        vec![all / n as f64]
    } else {
        (0..=nseg - 4)
            .map(|j| sums[j..j + 4].iter().sum::<f64>() / (4 * seg) as f64)
            .collect()
    };
    let gated: Vec<f64> = blocks
        .iter()
        .copied()
        .filter(|p| *p > 0.0 && lufs(*p) > -70.0)
        .collect();
    if gated.is_empty() {
        return f32::NEG_INFINITY;
    }
    let rel = lufs(gated.iter().sum::<f64>() / gated.len() as f64) - 10.0;
    let kept: Vec<f64> = gated.into_iter().filter(|p| lufs(*p) > rel).collect();
    if kept.is_empty() {
        return f32::NEG_INFINITY;
    }
    let l = lufs(kept.iter().sum::<f64>() / kept.len() as f64) as f32;
    if l.is_finite() {
        l
    } else {
        f32::NEG_INFINITY
    }
}

/// The mono mix at one frame.
fn mono_at(a: &Audio, i: usize) -> f32 {
    let v = match a.ch.len() {
        0 => 0.0,
        1 => a.ch[0][i],
        _ => 0.5 * (a.ch[0][i] + a.ch[1][i]),
    };
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// Upward zero crossings of `m` in `a..b`: frames i with m[i - 1] < 0 <= m[i].
fn upward(m: &[f32], a: usize, b: usize) -> impl Iterator<Item = usize> + '_ {
    (a.max(1)..b.min(m.len())).filter(move |&i| m[i - 1] < 0.0 && m[i] >= 0.0)
}

/// Normalised cross-correlation of the `w` frames before `x` with the
/// `w` frames before `y`.
fn ncc_before(m: &[f32], x: usize, y: usize, w: usize) -> f32 {
    let w = w.min(x).min(y);
    if w == 0 {
        return 0.0;
    }
    let (p, q) = (&m[x - w..x], &m[y - w..y]);
    let (mut s, mut ep, mut eq) = (0.0f64, 0.0f64, 0.0f64);
    for (u, v) in p.iter().zip(q) {
        s += *u as f64 * *v as f64;
        ep += *u as f64 * *u as f64;
        eq += *v as f64 * *v as f64;
    }
    if ep <= 1e-20 || eq <= 1e-20 {
        return 0.0;
    }
    (s / (ep * eq).sqrt()) as f32
}

/// The best loop inside frames `start..end`: a loop end near `end` (an
/// upward zero crossing in the last 50 ms) and a loop start after
/// `start` (also an upward zero crossing), at least `min_len` frames
/// long, where the 30 ms before the end match the 30 ms before the start
/// best (normalised cross-correlation). A coarse pass on a decimated mono
/// copy picks the 24 best start regions for the end nearest `end`; a fine
/// pass tries every start crossing there against the end candidates at
/// full rate. Returns (loop start, loop end, score 0..1).
pub fn find_loop(
    a: &Audio,
    start: usize,
    end: usize,
    min_len: usize,
) -> Option<(usize, usize, f32)> {
    let rate = a.rate;
    let m = a.mono();
    let n = m.len();
    let end = end.min(n);
    if !(rate.is_finite() && rate > 0.0) || start >= end {
        return None;
    }
    let min_len = min_len.max(16);
    if end - start < min_len + 2 {
        return None;
    }
    let m: Vec<f32> = m
        .into_iter()
        .map(|v| if v.is_finite() { v } else { 0.0 })
        .collect();
    let w = ((0.03 * rate) as usize).clamp(32, 2048).min(min_len);
    let reach = ((0.05 * rate) as usize).max(16).min(end - start - min_len);
    let mut ends: Vec<usize> = upward(&m, end - reach, end + 1).collect();
    ends.reverse();
    ends.truncate(12);
    if ends.is_empty() {
        ends.push(end);
    }
    let le0 = ends[0];
    let last_start = le0.checked_sub(min_len)?;
    if last_start < start.max(1) {
        return None;
    }
    // Coarse: decimate so the search costs about 3e7 products.
    let span = (last_start - start) as f64;
    let mut d = ((span * w as f64 / 3e7).sqrt().ceil() as usize).max(1);
    d = d.min((w / 16).max(1));
    let md: Vec<f32> = m
        .chunks(d)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    let wd = (w / d).max(1);
    let qe = le0 / d;
    // The template ends `off` frames before the loop end.
    let off = le0 - qe * d;
    let mut peaks: Vec<(usize, f32)> = Vec::new();
    if qe >= wd {
        let t = &md[qe - wd..qe];
        let et: f64 = t.iter().map(|v| (*v as f64) * (*v as f64)).sum();
        let qa = start.div_ceil(d).max(wd);
        let qb = last_start / d;
        if et > 1e-20 && qa <= qb {
            let mut pre = vec![0.0f64; md.len() + 1];
            for (i, v) in md.iter().enumerate() {
                pre[i + 1] = pre[i] + (*v as f64) * (*v as f64);
            }
            let ncc: Vec<f32> = (qa..=qb)
                .map(|q| {
                    let s = &md[q - wd..q];
                    let eq = pre[q] - pre[q - wd];
                    if eq <= 1e-20 {
                        return 0.0;
                    }
                    let dot: f64 = t.iter().zip(s).map(|(x, y)| *x as f64 * *y as f64).sum();
                    (dot / (et * eq).sqrt()) as f32
                })
                .collect();
            for i in 0..ncc.len() {
                let l = if i > 0 { ncc[i - 1] } else { f32::MIN };
                let r = ncc.get(i + 1).copied().unwrap_or(f32::MIN);
                if ncc[i] >= l && ncc[i] > r {
                    peaks.push(((qa + i) * d + off, ncc[i]));
                }
            }
            peaks.sort_by(|x, y| y.1.total_cmp(&x.1));
            peaks.truncate(24);
        }
    }
    // Fine: the start crossings around each coarse peak.
    let mut best: Option<(usize, usize, f32)> = None;
    for &(p, _) in &peaks {
        let lo = p.saturating_sub(2 * d).max(start).max(1);
        let hi = (p + 2 * d + 1).min(last_start + 1);
        for ls in upward(&m, lo, hi) {
            for &le in &ends {
                if le < ls + min_len {
                    continue;
                }
                let s = ncc_before(&m, le, ls, w);
                if best.is_none_or(|b| s > b.2) {
                    best = Some((ls, le, s));
                }
            }
        }
    }
    if best.is_none() {
        if let Some(&(p, s)) = peaks.first() {
            best = Some((p.clamp(start, last_start), le0, s));
        }
    }
    best.map(|(ls, le, s)| (ls, le, s.clamp(0.0, 1.0)))
}

/// Bake a seamless loop: the `xfade` frames before `le` fade (equal
/// power) into the frames before `ls`, so the last frame of the loop is
/// the one before `ls` and playing `ls..le` round and round has no seam.
/// The same length; only the frames `le - xfade..le` change.
pub fn crossfade_loop(a: &Audio, ls: usize, le: usize, xfade: usize) -> Audio {
    let n = a.len();
    let le = le.min(n);
    let mut out = a.clone();
    if ls >= le {
        return out;
    }
    let xf = xfade.min(ls).min(le - ls);
    if xf == 0 {
        return out;
    }
    let q = std::f32::consts::FRAC_PI_2;
    for (o, src) in out.ch.iter_mut().zip(&a.ch) {
        for i in 0..xf {
            let t = (i + 1) as f32 / xf as f32;
            let j = le - xf + i;
            o[j] = src[j] * (t * q).cos() + src[ls - xf + i] * (t * q).sin();
        }
    }
    out
}

/// The nearest zero crossing to `at` within `radius` frames: a frame i
/// where the mono mix changes sign between i - 1 and i (a sample of
/// exactly 0 counts as positive). Without one, the quietest frame in
/// reach.
pub fn zero_crossing(a: &Audio, at: usize, radius: usize) -> usize {
    let n = a.len();
    if n == 0 {
        return 0;
    }
    let at = at.min(n);
    let neg = |i: usize| mono_at(a, i) < 0.0;
    let crossing = |i: usize| i >= 1 && i < n && neg(i - 1) != neg(i);
    for d in 0..=radius {
        if d <= at && crossing(at - d) {
            return at - d;
        }
        if at + d < n && crossing(at + d) {
            return at + d;
        }
        if d > at && at + d >= n {
            break;
        }
    }
    let lo = at.saturating_sub(radius);
    let hi = (at + radius).min(n - 1);
    let mut best = at.min(n - 1);
    for i in lo..=hi {
        let (v, b) = (mono_at(a, i).abs(), mono_at(a, best).abs());
        if v < b || (v == b && i.abs_diff(at) < best.abs_diff(at)) {
            best = i;
        }
    }
    best
}

/// Auto-trim bounds: from the first to the last frame above `threshold_db`
/// (any channel), with 2 ms before and 4 ms after so soft attacks and
/// tails are kept. Returns (start, end) as a frame range; (0, 0) when
/// nothing is above the threshold.
pub fn trim_bounds(a: &Audio, threshold_db: f32) -> (usize, usize) {
    let n = a.len();
    if n == 0 {
        return (0, 0);
    }
    let thr = if threshold_db.is_nan() {
        0.0
    } else {
        db_to_gain(threshold_db.min(0.0))
    };
    let above = |i: usize| a.ch.iter().any(|c| c[i].abs() > thr);
    let Some(first) = (0..n).find(|&i| above(i)) else {
        return (0, 0);
    };
    let last = (first..n).rev().find(|&i| above(i)).unwrap_or(first);
    let rate = if a.rate.is_finite() {
        a.rate.max(0.0)
    } else {
        0.0
    };
    let pre = (0.002 * rate) as usize;
    let post = (0.004 * rate) as usize;
    (first.saturating_sub(pre), (last + 1 + post).min(n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::dsp::Noise;
    use std::f32::consts::TAU;

    const SR: f32 = 48000.0;

    fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (TAU * f * i as f32 / SR).sin())
            .collect()
    }

    fn cents_off(hz: f32, want: f32) -> f32 {
        1200.0 * (hz / want).log2()
    }

    #[test]
    fn pitch_of_sines_and_harmonic_tones() {
        let n = (0.6 * SR) as usize;
        for (want, midi) in [(110.0f32, 45u8), (329.6276, 64), (1046.502, 84)] {
            let a = Audio::new(SR, vec![sine(want, 0.5, n)]);
            let p = detect_pitch(&a).expect("sine");
            assert_eq!(p.midi, midi, "{want} {p:?}");
            assert!(cents_off(p.hz, want).abs() < 10.0, "{want} {p:?}");
            assert!(p.confidence > 0.7);
            // A plucked harmonic tone with a strong second harmonic.
            let x: Vec<f32> = (0..n)
                .map(|i| {
                    let t = i as f32 / SR;
                    let env = (-t / 0.4).exp();
                    let mut v = 0.0;
                    for h in 1..=8 {
                        let amp = if h == 2 { 0.8 } else { 0.6 / h as f32 };
                        let f = want * h as f32;
                        if f < 0.45 * SR {
                            v += amp * (TAU * f * t + h as f32).sin();
                        }
                    }
                    env * v
                })
                .collect();
            let p = detect_pitch(&Audio::new(SR, vec![x.clone(), x])).expect("tone");
            assert_eq!(p.midi, midi, "{want} {p:?}");
            assert!(cents_off(p.hz, want).abs() < 10.0, "{want} {p:?}");
        }
        let mut rng = Noise::new(9);
        let noise: Vec<f32> = (0..n).map(|_| 0.3 * rng.next()).collect();
        let p = detect_pitch(&Audio::new(SR, vec![noise]));
        assert!(p.is_none_or(|p| p.confidence < 0.3), "{p:?}");
    }

    /// Short decaying 2 kHz bursts at the beats, `secs` long.
    fn clicks(bpm: f32, secs: f32) -> Vec<f32> {
        let n = (secs * SR) as usize;
        let period = 60.0 / bpm * SR;
        let mut x = vec![0.0f32; n];
        let mut b = 0;
        loop {
            let at = (b as f32 * period).round() as usize;
            if at >= n {
                break;
            }
            for k in 0..480.min(n - at) {
                let t = k as f32 / SR;
                x[at + k] += 0.8 * (-t / 0.003).exp() * (TAU * 2000.0 * t).sin();
            }
            b += 1;
        }
        x
    }

    #[test]
    fn tempo_of_click_tracks_and_a_loop() {
        for (bpm, secs) in [(90.0f32, 3.3f32), (120.0, 3.1), (140.0, 3.2)] {
            let t = detect_tempo(&Audio::new(SR, vec![clicks(bpm, secs)])).expect("tempo");
            assert!((t.bpm - bpm).abs() < 1.0, "{bpm} {t:?}");
        }
        // Two bars at 120: kick on the beats, hats on the eighths.
        let n = (4.0 * SR) as usize;
        let mut x = vec![0.0f32; n];
        let mut rng = Noise::new(2);
        for e in 0..16 {
            let at = e * n / 16;
            for k in 0..2400.min(n - at) {
                let t = k as f32 / SR;
                let hat = 0.2 * (-t / 0.01).exp() * rng.next();
                let kick = if e % 2 == 0 {
                    0.7 * (-t / 0.05).exp() * (TAU * 55.0 * t).sin()
                } else {
                    0.0
                };
                x[at + k] += hat + kick;
            }
        }
        let t = detect_tempo(&Audio::new(SR, vec![x.clone(), x])).expect("loop");
        assert_eq!(t.beats, 8, "{t:?}");
        assert!((t.bpm - 120.0).abs() < 0.01, "{t:?}");
        let mut rng = Noise::new(4);
        let noise: Vec<f32> = (0..2 * SR as usize).map(|_| 0.3 * rng.next()).collect();
        let t = detect_tempo(&Audio::new(SR, vec![noise]));
        assert!(t.is_none_or(|t| t.confidence < 0.5), "{t:?}");
    }

    #[test]
    fn loudness_matches_bs1770() {
        let n = (2.0 * SR) as usize;
        let full = sine(997.0, 1.0, n);
        let l = loudness_lufs(&Audio::new(SR, vec![full]));
        assert!((l + 3.01).abs() < 0.05, "{l}");
        // EBU Tech 3341 case 1: a 1 kHz stereo sine at -23 dBFS reads -23.
        let x = sine(1000.0, db_to_gain(-23.0), n);
        let l = loudness_lufs(&Audio::new(SR, vec![x.clone(), x]));
        assert!((l + 23.0).abs() < 0.1, "{l}");
        // One channel of -20 dBFS reads about -23.
        let x = sine(1000.0, 0.1, n);
        let l = loudness_lufs(&Audio::new(SR, vec![x]));
        assert!((l + 23.0).abs() < 0.5, "{l}");
        // At 44.1 kHz too.
        let x: Vec<f32> = (0..88200)
            .map(|i| (TAU * 997.0 * i as f32 / 44100.0).sin())
            .collect();
        let l = loudness_lufs(&Audio::new(44100.0, vec![x]));
        assert!((l + 3.01).abs() < 0.05, "{l}");
        // The relative gate drops a quiet half (-60 dB after a second of
        // -23 LUFS): without it the reading would be 3 dB lower; the blocks
        // across the step still count.
        let mut x = sine(1000.0, 0.1, n);
        for v in x[n / 2..].iter_mut() {
            *v *= 0.001;
        }
        let l = loudness_lufs(&Audio::new(SR, vec![x]));
        assert!(l < -23.0 && l > -24.0, "{l}");
        assert_eq!(loudness_lufs(&Audio::silence(SR, 2, n)), f32::NEG_INFINITY);
    }

    #[test]
    fn loop_points_seam_and_crossfade() {
        let n = (2.0 * SR) as usize;
        let mut ph = 0.0f32;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                let f = 220.0 * (1.0 + 0.004 * (TAU * 0.8 * t).sin());
                ph += TAU * f / SR;
                (0.5 + 0.1 * (TAU * 0.5 * t).sin()) * (ph.sin() + 0.3 * (2.0 * ph).sin())
            })
            .collect();
        let a = Audio::new(SR, vec![x.clone()]);
        let own = x.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        let (ls, le, score) = find_loop(&a, 1000, n, n / 3).expect("loop");
        assert!(ls >= 1000 && le <= n && le - ls >= n / 3);
        assert!(score > 0.9, "{score}");
        let step = (x[ls] - x[le - 1]).abs();
        assert!(step < own, "seam {step} own {own}");
        let b = crossfade_loop(&a, ls, le, 480);
        assert_eq!(b.len(), n);
        assert_eq!(b.ch[0][..le - 480], x[..le - 480]);
        assert_eq!(b.ch[0][le..], x[le..]);
        let step = (b.ch[0][ls] - b.ch[0][le - 1]).abs();
        assert!(step < own, "baked seam {step}");
        // Zero crossings.
        for at in [500usize, 12345, 70000] {
            let z = zero_crossing(&a, at, 400);
            assert!(z.abs_diff(at) <= 400);
            assert!((x[z - 1] < 0.0) != (x[z] < 0.0), "{at} {z}");
        }
    }

    #[test]
    fn trim_finds_the_padding() {
        let n = SR as usize;
        let lead = 9600;
        let tail = 4800;
        let mut x = vec![0.0f32; lead];
        x.extend(sine(440.0, 0.5, n));
        x.extend(vec![0.0f32; tail]);
        let (s, e) = trim_bounds(&Audio::new(SR, vec![x.clone()]), -60.0);
        let ms = (0.005 * SR) as usize;
        assert!(s.abs_diff(lead) <= ms, "{s}");
        assert!(e.abs_diff(lead + n) <= ms, "{e}");
        assert_eq!(trim_bounds(&Audio::silence(SR, 1, 100), -60.0), (0, 0));
    }

    #[test]
    fn nothing_breaks_on_odd_input() {
        let inputs = [
            Audio::new(SR, vec![]),
            Audio::new(SR, vec![vec![0.5]]),
            Audio::new(SR, vec![vec![0.1, -0.2, 0.3], vec![0.0, 0.0, 0.0]]),
            Audio::silence(SR, 2, 3000),
            Audio::silence(SR, 1, 2 * SR as usize),
            Audio::new(0.0, vec![vec![0.3; 100]]),
            Audio::new(f32::NAN, vec![vec![0.3; 100]]),
            Audio::new(8000.0, vec![sine(50.0, 0.5, 200)]),
        ];
        for a in &inputs {
            assert!(detect_pitch(a).is_none());
            assert!(detect_tempo(a).is_none());
            let l = loudness_lufs(a);
            assert!(l.is_finite() || l == f32::NEG_INFINITY);
            let n = a.len();
            if let Some((s, e, sc)) = find_loop(a, 0, n, 16) {
                assert!(s < e && e <= n && sc.is_finite());
            }
            assert_eq!(crossfade_loop(a, 1, n, 100).len(), n);
            assert!(zero_crossing(a, n + 5, 10) <= n);
            let (s, e) = trim_bounds(a, -60.0);
            assert!(s <= e && e <= n);
        }
    }
}

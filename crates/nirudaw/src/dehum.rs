//! HUM (1.10.0): mains hum and buzz taken out of a clip, the music
//! around it left as it was.
//!
//! NIRUREPAIR's hum module is a bank of fixed notches, made for real time
//! (it cannot look ahead and has to guess the mains). Offline the hum can
//! be measured first and then subtracted:
//!
//! 1. The fundamental is measured to a hundredth of a hertz: each
//!    harmonic is mixed down to 0 Hz and its energy summed over 4 second
//!    windows for every candidate frequency within 0.4 Hz of 50 (or 60;
//!    AUTO tries both), against the energy 3 to 5 Hz beside it. Mains
//!    drifts (49.9 to 50.1 Hz is common), so it is then followed: the same
//!    search every second, within 0.2 Hz of the whole clip's value.
//! 2. Each harmonic's amplitude and phase are measured along that drifting
//!    frequency, slowly (a smoothing about 3 seconds wide), with the parts
//!    where something else plays in the band (a bass note) weighed down,
//!    so the measurement stays on the hum.
//! 3. That hum is subtracted (AMOUNT of it). Nothing else is filtered:
//!    there is no notch and no phase shift anywhere, so a bass under the
//!    hum keeps its low end and its attack. What goes is a band about
//!    0.5 Hz wide that follows each harmonic; a bass note at 49 Hz or
//!    55 Hz is 1 Hz or more away from it and stays (tested). A note held
//!    exactly on a harmonic for many seconds would be taken with it.
//!
//! Everything is zero phase and lined up with the input to the sample.
use serde::{Deserialize, Serialize};

/// Harmonics in BUZZ (the fundamental counts as one): up to 2 kHz at 50 Hz.
pub const BUZZ_HARMONICS: usize = 40;
pub const MAX_HARMONICS: usize = 16;
/// How far from 50 or 60 Hz the fundamental is looked for, and how far a
/// second may drift from the whole clip's value (Hz).
const SEARCH_HZ: f64 = 0.4;
const TRACK_HZ: f64 = 0.2;
/// The window of the frequency measurement (seconds), and its step when
/// following the drift.
const WIN_S: f64 = 4.0;
const TRACK_STEP_S: f64 = 1.0;
/// The amplitude smoothing of harmonic `h` (0: the fundamental): four
/// running means of this length (seconds). Longest at the bottom, where a
/// bass plays a hertz from the hum; shorter higher up, where the hum's
/// phase wanders faster (each harmonic wanders by its number).
fn smooth_s(h: usize) -> f64 {
    match h {
        0 | 1 => 2.0,
        2..=7 => 1.5,
        _ => 1.0,
    }
}

/// Which mains.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mains {
    Fifty,
    Sixty,
    Auto,
}

/// HUM's settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub mains: Mains,
    /// 1..=16 (the fundamental counts as one).
    pub harmonics: usize,
    /// More harmonics, up to `BUZZ_HARMONICS` (a single coil's buzz).
    #[serde(default)]
    pub buzz: bool,
    /// 0..1 of the hum taken away.
    pub amount: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mains: Mains::Fifty,
            harmonics: 8,
            buzz: false,
            amount: 1.0,
        }
    }
}

/// What was found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// 50 or 60.
    pub base: f32,
    /// The fundamental over the clip, and the lowest and highest it
    /// drifted to (Hz).
    pub hz: f32,
    pub lo: f32,
    pub hi: f32,
    /// The harmonics taken away.
    pub harmonics: usize,
    /// The harmonics that stand out of the music (6 dB or more).
    pub strong: usize,
    /// The hum's level (dBFS, RMS of what is taken away, first channel).
    pub level_db: f32,
    /// Whether the hum was clearly there (AUTO does nothing without).
    pub clear: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct C {
    re: f64,
    im: f64,
}

impl C {
    #[inline]
    fn mul(self, o: C) -> C {
        C {
            re: self.re * o.re - self.im * o.im,
            im: self.re * o.im + self.im * o.re,
        }
    }
    #[inline]
    fn conj(self) -> C {
        C {
            re: self.re,
            im: -self.im,
        }
    }
    #[inline]
    fn scale(self, k: f64) -> C {
        C {
            re: self.re * k,
            im: self.im * k,
        }
    }
    #[inline]
    fn add(self, o: C) -> C {
        C {
            re: self.re + o.re,
            im: self.im + o.im,
        }
    }
    #[inline]
    fn sub(self, o: C) -> C {
        C {
            re: self.re - o.re,
            im: self.im - o.im,
        }
    }
    fn norm(self) -> f64 {
        (self.re * self.re + self.im * self.im).sqrt()
    }
    fn norm_sqr(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
}

/// The frequency over time: points (sample, Hz), linear between them,
/// constant before the first and after the last.
#[derive(Clone, Debug)]
struct Track {
    pts: Vec<(f64, f64)>,
}

impl Track {
    fn flat(hz: f64) -> Track {
        Track {
            pts: vec![(0.0, hz)],
        }
    }
}

/// The phase of the fundamental, sample by sample (the same every time
/// it runs over the same track).
struct Phase<'a> {
    track: &'a Track,
    rate: f64,
    seg: usize,
    theta: f64,
}

impl<'a> Phase<'a> {
    fn new(track: &'a Track, rate: u32) -> Self {
        Phase {
            track,
            rate: rate as f64,
            seg: 0,
            theta: 0.0,
        }
    }

    fn hz(&mut self, n: f64) -> f64 {
        let p = &self.track.pts;
        if n <= p[0].0 || p.len() == 1 {
            return p[0].1;
        }
        while self.seg + 1 < p.len() && p[self.seg + 1].0 <= n {
            self.seg += 1;
        }
        if self.seg + 1 >= p.len() {
            return p[p.len() - 1].1;
        }
        let (a, b) = (p[self.seg], p[self.seg + 1]);
        a.1 + (b.1 - a.1) * (n - a.0) / (b.0 - a.0)
    }

    /// e^(i theta) of sample `n` (called with n = 0, 1, 2, ...).
    #[inline]
    fn next(&mut self, n: usize) -> C {
        let (s, c) = self.theta.sin_cos();
        let f = self.hz(n as f64);
        self.theta += std::f64::consts::TAU * f / self.rate;
        if self.theta > 1e4 {
            self.theta %= std::f64::consts::TAU;
        }
        C { re: c, im: s }
    }
}

/// Every harmonic of `x` mixed down along `track`, through two running
/// means of one mains period (zero at the other harmonics) and kept every
/// half period: (the sum, the weight) per kept sample, and the sample the
/// first one is centred on and the step between them.
struct Bands {
    /// [harmonic][k]: the mixed-down value (the sum over the weight of
    /// the window, zero where nothing was read), and the weight.
    z: Vec<Vec<C>>,
    w: Vec<f64>,
    t0: f64,
    step: f64,
}

fn mix_down(x: &[f32], rate: u32, track: &Track, base: f64, hs: usize) -> Bands {
    let n = x.len();
    let m = ((rate as f64 / base).round() as usize).max(2);
    let d = (m / 2).max(1);
    let mut ph = Phase::new(track, rate);
    let mut r1 = vec![vec![C::default(); m]; hs];
    let mut r2 = vec![vec![C::default(); m]; hs];
    let mut s1 = vec![C::default(); hs];
    let mut s2 = vec![C::default(); hs];
    let (mut w1r, mut w2r) = (vec![0.0f64; m], vec![0.0f64; m]);
    let (mut w1, mut w2) = (0.0f64, 0.0f64);
    let mut u = vec![Vec::with_capacity(n / d + 4); hs];
    let mut w = Vec::with_capacity(n / d + 4);
    let mut pos = 0usize;
    let norm = 1.0 / (m * m) as f64;
    let mut q = vec![C::default(); hs];
    for i in 0..n + 2 * m {
        let (v, ind) = match x.get(i) {
            Some(v) => (*v as f64, 1.0),
            None => (0.0, 0.0),
        };
        let p = ph.next(i);
        let mut h = C { re: 1.0, im: 0.0 };
        for qh in q.iter_mut() {
            h = h.mul(p);
            *qh = h;
        }
        for k in 0..hs {
            let val = q[k].conj().scale(v);
            s1[k] = s1[k].add(val).sub(r1[k][pos]);
            r1[k][pos] = val;
            s2[k] = s2[k].add(s1[k]).sub(r2[k][pos]);
            r2[k][pos] = s1[k];
        }
        w1 += ind - w1r[pos];
        w1r[pos] = ind;
        w2 += w1 - w2r[pos];
        w2r[pos] = w1;
        pos = (pos + 1) % m;
        if (i + 1) % d == 0 {
            for k in 0..hs {
                u[k].push(s2[k].scale(norm));
            }
            w.push(w2 * norm);
        }
    }
    let z = u
        .iter()
        .map(|uh| {
            uh.iter()
                .zip(&w)
                .map(|(v, wk)| {
                    if *wk > 1e-6 {
                        v.scale(1.0 / wk)
                    } else {
                        C::default()
                    }
                })
                .collect()
        })
        .collect();
    Bands {
        z,
        w,
        // Kept at i = (k + 1) d - 1, centred m - 1 samples earlier.
        t0: d as f64 - 1.0 - (m as f64 - 1.0),
        step: d as f64,
    }
}

impl Bands {
    /// The band's value at kept sample k (sum over weight).
    fn z(&self, h: usize, k: usize) -> C {
        self.z[h][k]
    }

    fn len(&self) -> usize {
        self.w.len()
    }

    /// The energy of harmonic `h` (0: the fundamental) at `off` Hz from
    /// where it was mixed down, over kept samples a..b (Hann).
    fn energy(&self, h: usize, a: usize, b: usize, off: f64, rate: u32) -> f64 {
        if b <= a + 1 {
            return 0.0;
        }
        let dt = self.step / rate as f64;
        let w = -std::f64::consts::TAU * off * dt;
        let rot = C {
            re: w.cos(),
            im: w.sin(),
        };
        let mut e = C { re: 1.0, im: 0.0 };
        let mut acc = C::default();
        // The Hann window by a turning phasor (no cosine per sample).
        let wa = std::f64::consts::TAU / (b - a) as f64;
        let wrot = C {
            re: wa.cos(),
            im: wa.sin(),
        };
        let mut wp = C { re: 1.0, im: 0.0 };
        let z = &self.z[h];
        for zk in &z[a..b] {
            let win = 0.5 - 0.5 * wp.re;
            acc = acc.add(zk.mul(e).scale(win));
            e = e.mul(rot);
            wp = wp.mul(wrot);
        }
        acc.norm_sqr()
    }
}

/// The level beside harmonic `h` over kept samples a..b: the median of
/// its energy 1 to 6 Hz either side (a median, so that a note's partial
/// near the hum does not count as the floor).
fn floor_near(b: &Bands, h: usize, a0: usize, a1: usize, rate: u32) -> f64 {
    let mut e: Vec<f64> = (4..=24)
        .flat_map(|k| [-0.25 * k as f64, 0.25 * k as f64])
        .map(|o| b.energy(h, a0, a1, o, rate))
        .collect();
    let mid = e.len() / 2;
    e.select_nth_unstable_by(mid, |p, q| p.total_cmp(q));
    e[mid].max(1e-30)
}

/// How much each harmonic stands out of its floor at offset `d` (Hz of
/// the fundamental), per window: [window][harmonic].
fn standing(
    b: &Bands,
    rate: u32,
    segs: &[(usize, usize)],
    refs: &[Vec<f64>],
    d: f64,
) -> Vec<Vec<f64>> {
    segs.iter()
        .zip(refs)
        .map(|((a0, a1), r)| {
            r.iter()
                .enumerate()
                .map(|(h, f)| b.energy(h, *a0, *a1, (h + 1) as f64 * d, rate) / f)
                .collect()
        })
        .collect()
}

/// The best offset from `centre` within `span` Hz (steps of `step`):
/// each window and harmonic counts with the log of how far it stands out
/// of its floor (`weights` per harmonic), so a loud note in one harmonic
/// or one window does not decide alone. Refined between the steps.
#[allow(clippy::too_many_arguments)]
fn best_offset(
    b: &Bands,
    rate: u32,
    segs: &[(usize, usize)],
    refs: &[Vec<f64>],
    centre: f64,
    span: f64,
    step: f64,
    weights: &[f64],
) -> (f64, f64, f64) {
    let steps = (span / step).round() as i64;
    let mut sc = Vec::with_capacity((2 * steps + 1) as usize);
    for s in -steps..=steps {
        let d = centre + s as f64 * step;
        let st = standing(b, rate, segs, refs, d);
        let t: f64 = st
            .iter()
            .map(|w| {
                w.iter()
                    .zip(weights)
                    .map(|(r, wt)| wt * (1.0 + r).ln())
                    .sum::<f64>()
            })
            .sum::<f64>()
            / segs.len().max(1) as f64;
        sc.push(t);
    }
    let (i, &top) = sc
        .iter()
        .enumerate()
        .max_by(|p, q| p.1.total_cmp(q.1))
        .unwrap_or((0, &0.0));
    let mean = sc.iter().sum::<f64>() / sc.len().max(1) as f64;
    let mut d = centre + (i as i64 - steps) as f64 * step;
    if i > 0 && i + 1 < sc.len() {
        let (l, r) = (sc[i - 1], sc[i + 1]);
        let den = l - 2.0 * top + r;
        if den < 0.0 {
            d += step * (0.5 * (l - r) / den).clamp(-0.5, 0.5);
        }
    }
    (d, top, mean)
}

/// The windows of the frequency measurement over the kept samples.
fn windows(len: usize, win: usize, hop: usize) -> Vec<(usize, usize)> {
    if len <= win {
        return vec![(0, len)];
    }
    let mut v = Vec::new();
    let mut a = 0;
    while a + win <= len {
        v.push((a, a + win));
        a += hop;
    }
    if v.last().is_some_and(|l| l.1 < len) {
        v.push((len - win, len));
    }
    v
}

/// The fundamental of `base` mains in `mono`: the bands, its offset from
/// `base`, each harmonic's prominence (how far it stands out of its
/// floor, the mean over the windows) and the summed evidence.
fn measure(mono: &[f32], rate: u32, base: f64, hs: usize) -> (Bands, f64, Vec<f64>, f64) {
    let b = mix_down(mono, rate, &Track::flat(base), base, hs);
    let fd = rate as f64 / b.step;
    let win = ((WIN_S * fd) as usize).max(8);
    let segs = windows(b.len(), win, win);
    let refs: Vec<Vec<f64>> = segs
        .iter()
        .map(|(a0, a1)| (0..hs).map(|h| floor_near(&b, h, *a0, *a1, rate)).collect())
        .collect();
    let ones = vec![1.0; hs];
    let (d, _, _) = best_offset(&b, rate, &segs, &refs, 0.0, SEARCH_HZ, 0.01, &ones);
    let st = standing(&b, rate, &segs, &refs, d);
    let prom: Vec<f64> = (0..hs)
        .map(|h| st.iter().map(|w| w[h]).sum::<f64>() / st.len().max(1) as f64)
        .collect();
    let evidence = prom.iter().map(|p| p.max(1.0).ln()).sum();
    (b, d, prom, evidence)
}

/// The track made exact: the hum's phase measured along it on the
/// harmonics that stand out (`weights`), and how fast it still turns
/// (against the track) added to it. Run twice, it follows the mains to a
/// thousandth of a hertz.
fn refine(mono: &[f32], rate: u32, base: f64, track: &Track, weights: &[f64]) -> Track {
    let hs = weights.len();
    let b = mix_down(mono, rate, track, base, hs);
    let n = b.len();
    let dt = b.step / rate as f64;
    let lag = ((0.25 / dt) as usize).max(1);
    if n <= 2 * lag + 2 {
        return track.clone();
    }
    let amps: Vec<Option<Vec<C>>> = (0..hs)
        .map(|h| (weights[h] > 0.0).then(|| amplitude(&b, h, rate)))
        .collect();
    // The rate it turns at per kept sample, the harmonics weighed by their
    // level and number (a high harmonic shows a frequency error sooner).
    let mut dev = vec![0.0f64; n];
    let mut wsum = vec![0.0f64; n];
    for (h, a) in amps.iter().enumerate() {
        let Some(a) = a else { continue };
        let hh = (h + 1) as f64;
        for k in lag..n - lag {
            let r = a[k + lag].mul(a[k - lag].conj());
            let w = a[k].norm_sqr() * hh * hh;
            if w > 0.0 && r.norm_sqr() > 0.0 {
                let turn = r.im.atan2(r.re) / (std::f64::consts::TAU * hh * 2.0 * lag as f64 * dt);
                dev[k] += w * turn;
                wsum[k] += w;
            }
        }
    }
    // Every 0.25 s, the mean of 3 seconds around it (a calm track: its
    // noise would wander the phase of the high harmonics).
    let every = ((0.25 / dt) as usize).max(1);
    let half = ((1.5 / dt) as usize).max(1);
    let mut f = Phase::new(track, rate);
    let mut pts = Vec::new();
    let mut k = lag;
    while k < n - lag {
        let (a0, a1) = (k.saturating_sub(half).max(lag), (k + half).min(n - lag));
        let (num, den) = (a0..a1).fold((0.0, 0.0), |s, j| (s.0 + dev[j], s.1 + wsum[j]));
        let t = b.t0 + b.step * k as f64;
        let d = if den > 0.0 {
            (num / den).clamp(-0.05, 0.05)
        } else {
            0.0
        };
        pts.push((t, f.hz(t.max(0.0)) + d));
        k += every;
    }
    if pts.is_empty() {
        return track.clone();
    }
    Track { pts }
}

/// Whether a measurement shows a hum (two harmonics 8 dB over their
/// neighbourhood, or one 15 dB over).
fn is_clear(prom: &[f64]) -> bool {
    prom.iter().filter(|p| **p > 6.0).count() >= 2 || prom.iter().any(|p| *p > 30.0)
}

/// Running means of `len` (odd) over `x`, four times, the missing ends
/// left out of the mean (zero phase).
fn smooth4(x: &mut [C], wt: &mut [f64], len: usize) {
    let n = x.len();
    if n == 0 {
        return;
    }
    let r = len / 2;
    for _ in 0..4 {
        let mut px = vec![C::default(); n + 1];
        let mut pw = vec![0.0f64; n + 1];
        for i in 0..n {
            px[i + 1] = px[i].add(x[i]);
            pw[i + 1] = pw[i] + wt[i];
        }
        for i in 0..n {
            let (a, b) = (i.saturating_sub(r), (i + r + 1).min(n));
            let k = 1.0 / (b - a) as f64;
            x[i] = px[b].sub(px[a]).scale(k);
            wt[i] = (pw[b] - pw[a]) * k;
        }
    }
}

/// Harmonic `h`'s amplitude and phase along the track, per kept sample:
/// a slow mean of the mixed-down band, twice weighed again so that what
/// stands out of it (a note in the band) counts little.
fn amplitude(b: &Bands, h: usize, rate: u32) -> Vec<C> {
    let n = b.len();
    let fd = rate as f64 / b.step;
    let len = (((smooth_s(h) * fd) as usize) | 1).max(3);
    let z: Vec<C> = (0..n).map(|k| b.z(h, k)).collect();
    let mut rw: Vec<f64> = b.w.iter().map(|w| w.clamp(0.0, 1.0)).collect();
    let cover = rw.clone();
    let mut c = vec![C::default(); n];
    for pass in 0..3 {
        let mut num: Vec<C> = (0..n).map(|k| z[k].scale(rw[k])).collect();
        let mut den = rw.clone();
        smooth4(&mut num, &mut den, len);
        for k in 0..n {
            c[k] = if den[k] > 1e-9 {
                num[k].scale(1.0 / den[k])
            } else {
                C::default()
            };
        }
        if pass == 2 {
            break;
        }
        // How far each sample is from the slow mean, against the typical.
        let mut res: Vec<f64> = (0..n)
            .filter(|k| cover[*k] > 0.5)
            .map(|k| z[k].sub(c[k]).norm())
            .collect();
        if res.is_empty() {
            break;
        }
        let mid = res.len() / 2;
        res.select_nth_unstable_by(mid, |p, q| p.total_cmp(q));
        let scale = (res[mid] * 1.4826).max(1e-12) * 2.5;
        for k in 0..n {
            let r = z[k].sub(c[k]).norm() / scale;
            rw[k] = cover[k] / (1.0 + r * r);
        }
    }
    c
}

/// One channel with `amount` of the hum along `track` subtracted, and
/// the energy of that hum.
fn subtract(
    x: &[f32],
    rate: u32,
    track: &Track,
    base: f64,
    hs: usize,
    amount: f64,
) -> (Vec<f32>, f64) {
    let b = mix_down(x, rate, track, base, hs);
    let amps: Vec<Vec<C>> = (0..hs).map(|h| amplitude(&b, h, rate)).collect();
    let mut ph = Phase::new(track, rate);
    let last = b.len().saturating_sub(1);
    let mut level = 0.0f64;
    let y = x
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let p = ph.next(i);
            let pos = ((i as f64 - b.t0) / b.step).clamp(0.0, last as f64);
            let k = (pos.floor() as usize).min(last);
            let k2 = (k + 1).min(last);
            let t = pos - k as f64;
            let mut q = C { re: 1.0, im: 0.0 };
            let mut hum = 0.0f64;
            for a in amps.iter() {
                q = q.mul(p);
                let ck = a[k].scale(1.0 - t).add(a[k2].scale(t));
                hum += 2.0 * ck.mul(q).re;
            }
            level += hum * hum;
            (*v as f64 - amount * hum) as f32
        })
        .collect();
    (y, level)
}

/// HUM over `chans` (one or two channels of equal length) at `rate`.
/// Deterministic.
pub fn run(
    chans: &[Vec<f32>],
    rate: u32,
    s: &Settings,
    progress: &mut dyn FnMut(f32),
) -> (Vec<Vec<f32>>, Option<Found>) {
    let chans: Vec<&Vec<f32>> = chans.iter().take(2).collect();
    let n = chans.first().map(|c| c.len()).unwrap_or(0);
    let mut out: Vec<Vec<f32>> = chans.iter().map(|c| (*c).clone()).collect();
    // A second at least: the hum is measured over seconds.
    if n < rate as usize || rate < 8000 {
        return (out, None);
    }
    let mono: Vec<f32> = (0..n)
        .map(|i| chans.iter().map(|c| c[i]).sum::<f32>() / chans.len() as f32)
        .collect();
    let want = if s.buzz {
        BUZZ_HARMONICS
    } else {
        s.harmonics.clamp(1, MAX_HARMONICS)
    };
    // The harmonics measured (at most 16, all under 45 % of the rate).
    let fits = |base: f64, h: usize| (h as f64) * (base + SEARCH_HZ) < 0.45 * rate as f64;
    let bases: &[f64] = match s.mains {
        Mains::Fifty => &[50.0],
        Mains::Sixty => &[60.0],
        Mains::Auto => &[50.0, 60.0],
    };
    let mut pick: Option<(f64, Bands, f64, Vec<f64>, f64)> = None;
    for (i, base) in bases.iter().enumerate() {
        let hs = (1..=want.min(MAX_HARMONICS))
            .take_while(|h| fits(*base, *h))
            .count();
        let (b, d, prom, ev) = measure(&mono, rate, *base, hs.max(1));
        progress(0.1 * (i + 1) as f32);
        if pick.as_ref().is_none_or(|p| ev > p.4) {
            pick = Some((*base, b, d, prom, ev));
        }
    }
    let Some((base, bands, d, prom, _)) = pick else {
        return (out, None);
    };
    let clear = is_clear(&prom);
    if s.mains == Mains::Auto && !clear {
        return (
            out,
            Some(Found {
                base: base as f32,
                ..Default::default()
            }),
        );
    }
    let d = if clear { d } else { 0.0 };
    // Follow the drift: the same search every second, near `d`, on the
    // harmonics that stand out; then made exact from the hum's phase.
    let fd = rate as f64 / bands.step;
    let weights: Vec<f64> = prom
        .iter()
        .map(|p| if *p > 3.0 { 1.0 } else { 0.0 })
        .collect();
    let mut track = Track::flat(base + d);
    let win = ((WIN_S * fd) as usize).max(8);
    let hop = ((TRACK_STEP_S * fd) as usize).max(1);
    let strong = weights.iter().any(|w| *w > 0.0);
    if clear && strong && bands.len() > win + 2 * hop {
        let segs = windows(bands.len(), win, hop);
        let mut pts: Vec<(f64, f64)> = Vec::new();
        for (a0, a1) in &segs {
            let one = [(*a0, *a1)];
            let refs = vec![(0..weights.len())
                .map(|h| floor_near(&bands, h, *a0, *a1, rate))
                .collect::<Vec<f64>>()];
            let (o, top, mean) =
                best_offset(&bands, rate, &one, &refs, d, TRACK_HZ, 0.01, &weights);
            let t = bands.t0 + bands.step * (*a0 + *a1) as f64 / 2.0;
            // A window where the hum does not stand out keeps the clip's value.
            let o = if top > mean + 1.0 { o } else { d };
            pts.push((t, o));
        }
        // A median of three against a stray window.
        let raw = pts.clone();
        for i in 1..pts.len().saturating_sub(1) {
            let mut v = [raw[i - 1].1, raw[i].1, raw[i + 1].1];
            v.sort_by(|p, q| p.total_cmp(q));
            pts[i].1 = v[1];
        }
        track = Track {
            pts: pts.into_iter().map(|(t, o)| (t, base + o)).collect(),
        };
    }
    if clear && strong {
        for _ in 0..2 {
            track = refine(&mono, rate, base, &track, &weights);
        }
    }
    progress(0.3);
    let lo = track.pts.iter().map(|p| p.1).fold(f64::MAX, f64::min);
    let hi = track.pts.iter().map(|p| p.1).fold(f64::MIN, f64::max);
    let hz = track.pts.iter().map(|p| p.1).sum::<f64>() / track.pts.len() as f64;
    let hs = (1..=want)
        .take_while(|h| (*h as f64) * hi < 0.45 * rate as f64)
        .count();
    let amount = s.amount.clamp(0.0, 1.0) as f64;
    // Each channel on its own thread (the same work, the same result).
    progress(0.4);
    let track = &track;
    let done: Vec<(Vec<f32>, f64)> = std::thread::scope(|sc| {
        let jobs: Vec<_> = chans
            .iter()
            .map(|c| sc.spawn(move || subtract(c, rate, track, base, hs, amount)))
            .collect();
        jobs.into_iter()
            .zip(chans.iter())
            .map(|(j, c)| {
                j.join()
                    .unwrap_or_else(|_| subtract(c, rate, track, base, hs, amount))
            })
            .collect()
    });
    let level = done.first().map(|d| d.1).unwrap_or(0.0);
    for (o, (y, _)) in out.iter_mut().zip(done) {
        *o = y;
    }
    progress(1.0);
    let level_db = 10.0 * (level / n as f64).max(1e-30).log10();
    let found = Found {
        base: base as f32,
        hz: hz as f32,
        lo: lo as f32,
        hi: hi as f32,
        harmonics: hs,
        strong: prom.iter().filter(|p| **p > 4.0).count(),
        level_db: level_db as f32,
        clear,
    };
    (out, Some(found))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::denoise::tests::{noise, pluck};

    /// Hum: `hs` harmonics of a fundamental drifting from `f0` to `f1`
    /// (linear over the clip), the h-th at `amp / h` (odd ones louder),
    /// returned with its phase (radians) per sample.
    fn hum(n: usize, rate: u32, f0: f64, f1: f64, hs: usize, amp: f64) -> (Vec<f32>, Vec<f64>) {
        let mut th = 0.0f64;
        let mut x = Vec::with_capacity(n);
        let mut ph = Vec::with_capacity(n);
        for i in 0..n {
            let f = f0 + (f1 - f0) * i as f64 / n as f64;
            ph.push(th);
            let mut v = 0.0;
            for h in 1..=hs {
                let a = amp / h as f64 * if h % 2 == 1 { 1.0 } else { 0.6 };
                v += a * (h as f64 * th + 0.3 * h as f64).cos();
            }
            x.push(v as f32);
            th += std::f64::consts::TAU * f / rate as f64;
        }
        (x, ph)
    }

    /// The amplitude of harmonic h of `ph` in `x` (a least squares fit of
    /// its cosine and sine), over the middle of the clip.
    fn harmonic_amp(x: &[f32], ph: &[f64], h: usize) -> f64 {
        let (a, b) = (x.len() / 10, x.len() * 9 / 10);
        let (mut cc, mut ss, mut cs, mut xc, mut xs) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for i in a..b {
            let (s, c) = (h as f64 * ph[i]).sin_cos();
            let v = x[i] as f64;
            cc += c * c;
            ss += s * s;
            cs += c * s;
            xc += v * c;
            xs += v * s;
        }
        let det = cc * ss - cs * cs;
        let p = (xc * ss - xs * cs) / det;
        let q = (xs * cc - xc * cs) / det;
        (p * p + q * q).sqrt()
    }

    /// A bass line: notes at 49 Hz (G1, just under the hum) and 55 Hz
    /// (A1), plucked, with their harmonics.
    fn bass(n: usize, rate: u32) -> Vec<f32> {
        let mut x = vec![0.0f32; n];
        let mut t = rate as usize / 2;
        let mut k = 0;
        while t + rate as usize <= n {
            let f = if k % 2 == 0 { 49.0 } else { 55.0 };
            pluck(&mut x, rate, t, f, 0.4, 1.4);
            t += rate as usize * 3 / 2;
            k += 1;
        }
        x
    }

    fn snr(clean: &[f32], y: &[f32]) -> f64 {
        let (a, b) = (clean.len() / 20, clean.len() * 19 / 20);
        let s: f64 = clean[a..b].iter().map(|v| (*v as f64).powi(2)).sum();
        let e: f64 = (a..b)
            .map(|i| (y[i] as f64 - clean[i] as f64).powi(2))
            .sum();
        10.0 * (s / e.max(1e-30)).log10()
    }

    /// The level of `f` Hz in `x` over a..b (a Goertzel), dB.
    fn tone_db(x: &[f32], rate: u32, f: f64, a: usize, b: usize) -> f64 {
        let w = std::f64::consts::TAU * f / rate as f64;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, v) in x[a..b].iter().enumerate() {
            re += *v as f64 * (w * i as f64).cos();
            im += *v as f64 * (w * i as f64).sin();
        }
        20.0 * (2.0 * (re * re + im * im).sqrt() / (b - a) as f64)
            .max(1e-12)
            .log10()
    }

    #[test]
    fn hum_comes_down_at_every_harmonic_and_the_bass_stays() {
        for rate in [44_100u32, 48_000, 96_000] {
            let n = 12 * rate as usize;
            let (h, ph) = hum(n, rate, 49.9, 50.1, 8, 0.02);
            let b = bass(n, rate);
            let nz = noise(n, 3);
            let clean: Vec<f32> = b.iter().zip(&nz).map(|(v, z)| v + 1e-4 * z).collect();
            let x: Vec<f32> = clean.iter().zip(&h).map(|(c, v)| c + v).collect();
            let (y, found) = run(
                std::slice::from_ref(&x),
                rate,
                &Settings::default(),
                &mut |_| {},
            );
            let f = found.expect("hum found");
            assert!(f.clear && f.base == 50.0, "{f:?}");
            assert!(f.lo < 49.97 && f.hi > 50.03, "drift followed: {f:?}");
            assert!((f.hz - 50.0).abs() < 0.03, "{f:?}");
            let mut worst = f64::MAX;
            let mut h1 = 0.0;
            let mut line = String::new();
            for k in 1..=8 {
                let before = harmonic_amp(&h, &ph, k);
                let err: Vec<f32> = y[0].iter().zip(&clean).map(|(a, c)| a - c).collect();
                let after = harmonic_amp(&err[..], &ph, k);
                let down = 20.0 * (before / after.max(1e-12)).log10();
                if k == 1 {
                    h1 = down;
                } else {
                    worst = worst.min(down);
                }
                line += &format!(" h{k} -{down:.1}");
            }
            let s_in = snr(&clean, &x[..]);
            let s_out = snr(&clean, &y[0]);
            // The bass notes' own level (the first G1 and A1), kept.
            let r = rate as usize;
            let g = (r / 2 + r / 10, r / 2 + r);
            let a = (2 * r + r / 10, 2 * r + r / 2 + r / 2);
            let dg = tone_db(&y[0], rate, 49.0, g.0, g.1) - tone_db(&clean, rate, 49.0, g.0, g.1);
            let da = tone_db(&y[0], rate, 55.0, a.0, a.1) - tone_db(&clean, rate, 55.0, a.0, a.1);
            eprintln!(
                "HUM {rate} Hz: found {:.2} Hz ({:.2} to {:.2}), dB down:{line}; SNR of the bass {s_in:.1} -> {s_out:.1} dB; G1 49 Hz {dg:+.2} dB, A1 55 Hz {da:+.2} dB",
                f.hz, f.lo, f.hi
            );
            // The fundamental shares its band with the loud bass a hertz
            // away (26 dB over the hum): it comes down less.
            assert!(
                h1 > 15.0,
                "{rate}: the fundamental only came down {h1:.1} dB"
            );
            assert!(
                worst > 25.0,
                "{rate}: a harmonic only came down {worst:.1} dB"
            );
            // Against all that is left (the hum's rest included).
            assert!(s_out > 30.0, "{rate}: the bass is changed: SNR {s_out:.1}");
            assert!(dg.abs() < 0.5 && da.abs() < 0.5, "{rate}: {dg} {da}");
        }
    }

    #[test]
    fn drifting_hum_comes_down_alone_and_under_a_guitar() {
        let rate = 48_000;
        let n = 12 * rate as usize;
        let (h, ph) = hum(n, rate, 49.9, 50.1, 8, 0.01);
        for guitar in [false, true] {
            let mut g = vec![0.0f32; n];
            if guitar {
                for k in 0..10 {
                    let f = [196.0, 247.0, 330.0][k % 3];
                    pluck(
                        &mut g,
                        rate,
                        rate as usize / 2 + k * rate as usize,
                        f,
                        0.3,
                        0.9,
                    );
                }
            }
            let nz = noise(n, 8);
            let clean: Vec<f32> = g.iter().zip(&nz).map(|(v, z)| v + 1e-4 * z).collect();
            let x: Vec<f32> = clean.iter().zip(&h).map(|(c, v)| c + v).collect();
            let (y, f) = run(&[x], rate, &Settings::default(), &mut |_| {});
            let f = f.expect("found");
            let err: Vec<f32> = y[0].iter().zip(&clean).map(|(a, c)| a - c).collect();
            let mut line = String::new();
            let mut worst = f64::MAX;
            for k in 1..=8 {
                let d = 20.0 * (harmonic_amp(&h, &ph, k) / harmonic_amp(&err, &ph, k)).log10();
                line += &format!(" h{k} -{d:.1}");
                worst = worst.min(d);
            }
            eprintln!(
                "HUM drifting 49.9 to 50.1 Hz{}: found {:.3} ({:.3} to {:.3}), dB down:{line}",
                if guitar { " under a guitar" } else { "" },
                f.hz,
                f.lo,
                f.hi
            );
            assert!(
                worst > if guitar { 25.0 } else { 30.0 },
                "{guitar}: {worst:.1}"
            );
            if guitar {
                // The guitar is untouched but for what is left of the hum.
                let s = snr(&clean, &y[0]);
                assert!(s > 30.0, "{s}");
            }
        }
    }

    #[test]
    fn auto_finds_sixty_and_does_nothing_without_hum() {
        let rate = 48_000;
        let n = 8 * rate as usize;
        let (h, ph) = hum(n, rate, 60.05, 60.05, 6, 0.01);
        let b = bass(n, rate);
        let x: Vec<f32> = b.iter().zip(&h).map(|(c, v)| c + v).collect();
        let s = Settings {
            mains: Mains::Auto,
            ..Default::default()
        };
        let (y, f) = run(std::slice::from_ref(&x), rate, &s, &mut |_| {});
        let f = f.expect("found");
        assert_eq!(f.base, 60.0);
        assert!((f.hz - 60.05).abs() < 0.02, "{f:?}");
        let err: Vec<f32> = y[0].iter().zip(&b).map(|(a, c)| a - c).collect();
        for k in 1..=6 {
            let d = 20.0 * (harmonic_amp(&h, &ph, k) / harmonic_amp(&err, &ph, k)).log10();
            assert!(d > 20.0, "60 Hz h{k}: {d:.1}");
        }
        // No hum at all: AUTO leaves the bass alone, bit for bit.
        let (y, f) = run(std::slice::from_ref(&b), rate, &s, &mut |_| {});
        assert!(!f.expect("an answer").clear);
        assert_eq!(y[0], b);
    }

    #[test]
    fn buzz_takes_the_high_harmonics_too_in_stereo() {
        let rate = 48_000;
        let n = 6 * rate as usize;
        let (h, ph) = hum(n, rate, 50.0, 50.0, 30, 0.01);
        let g: Vec<f32> = {
            let mut x = vec![0.0f32; n];
            pluck(&mut x, rate, rate as usize, 196.0, 0.3, 1.0);
            pluck(&mut x, rate, 3 * rate as usize, 247.0, 0.3, 1.0);
            x
        };
        let l: Vec<f32> = g.iter().zip(&h).map(|(a, b)| a + b).collect();
        let r: Vec<f32> = g.iter().zip(&h).map(|(a, b)| 0.8 * a - 0.5 * b).collect();
        let s = Settings {
            buzz: true,
            ..Default::default()
        };
        let (y, f) = run(&[l, r], rate, &s, &mut |_| {});
        assert_eq!(f.expect("found").harmonics, BUZZ_HARMONICS);
        let el: Vec<f32> = y[0].iter().zip(&g).map(|(a, b)| a - b).collect();
        let er: Vec<f32> = y[1].iter().zip(&g).map(|(a, b)| a - 0.8 * b).collect();
        for k in [1, 5, 13, 21, 29] {
            let a = harmonic_amp(&h, &ph, k);
            let dl = 20.0 * (a / harmonic_amp(&el, &ph, k)).log10();
            let dr = 20.0 * (0.5 * a / harmonic_amp(&er, &ph, k)).log10();
            eprintln!("BUZZ h{k}: left -{dl:.1} dB, right -{dr:.1} dB");
            assert!(dl > 20.0 && dr > 20.0, "h{k}: {dl:.1} {dr:.1}");
        }
    }

    #[test]
    fn amount_and_alignment() {
        let rate = 48_000;
        let n = 4 * rate as usize;
        let (h, ph) = hum(n, rate, 50.0, 50.0, 4, 0.02);
        // An impulse in the middle: it must stay where it is.
        let mut x = h.clone();
        let at = 2 * rate as usize + 17;
        x[at] += 0.8;
        let s = Settings {
            amount: 0.5,
            harmonics: 4,
            ..Default::default()
        };
        let (y, _) = run(&[x], rate, &s, &mut |_| {});
        let left = harmonic_amp(&y[0], &ph, 1) / harmonic_amp(&h, &ph, 1);
        assert!((left - 0.5).abs() < 0.05, "{left}");
        let peak = (at - 50..at + 50)
            .max_by(|a, b| y[0][*a].abs().total_cmp(&y[0][*b].abs()))
            .unwrap();
        assert_eq!(peak, at);
        assert!((y[0][at] - x_at(&h, at) - 0.8).abs() < 0.05);
    }

    fn x_at(h: &[f32], at: usize) -> f32 {
        0.5 * h[at]
    }

    #[test]
    fn renders_are_deterministic() {
        let rate = 44_100;
        let n = 3 * rate as usize;
        let (h, _) = hum(n, rate, 50.02, 49.98, 8, 0.01);
        let x: Vec<f32> = h.iter().zip(bass(n, rate)).map(|(a, b)| a + b).collect();
        let s = Settings::default();
        let a = run(std::slice::from_ref(&x), rate, &s, &mut |_| {}).0;
        let b = run(&[x], rate, &s, &mut |_| {}).0;
        assert_eq!(a, b);
    }
}

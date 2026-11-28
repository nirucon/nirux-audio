//! The measurements of one track, made on the analysis thread from the
//! samples the audio thread leaves in the track's ring:
//!
//! - loudness after ITU-R BS.1770 (K-weighting): momentary (400 ms),
//!   short-term (3 s) and a gated long-term level (an energy average of
//!   the momentary blocks with sound, about 10 s long) for the balance;
//! - sample peak and crest factor over 3 s;
//! - stereo width (side to mid), correlation, and the same below 150 Hz
//!   for the low-end mono check;
//! - a spectrum in `BANDS` log bands (20 Hz to 20 kHz, about a fifth of an
//!   octave each), smoothed short (300 ms) for the picture and long (gated,
//!   about 6 s) for the masking and the advice.
//!
//! Spectrum levels are calibrated so that a full-scale sine reads 0 dB in
//! its band and pink noise reads flat.
use niruaudio::dsp::fft::{hann, Complex, Fft};

pub const BANDS: usize = 48;
pub const LO_HZ: f32 = 20.0;
pub const HI_HZ: f32 = 20000.0;
pub const FLOOR_DB: f32 = -120.0;
/// Analyses per second.
pub const RATE_HZ: f32 = 20.0;
/// The low-end check's corner.
pub const LOW_HZ: f32 = 150.0;

/// The centre frequency of band `i`.
pub fn band_freq(i: usize) -> f32 {
    LO_HZ * (HI_HZ / LO_HZ).powf((i as f32 + 0.5) / BANDS as f32)
}

/// The lower edge of band `i` (`i == BANDS` gives the top edge).
pub fn band_edge(i: usize) -> f32 {
    LO_HZ * (HI_HZ / LO_HZ).powf(i as f32 / BANDS as f32)
}

/// The band that holds `f`.
pub fn band_of(f: f32) -> usize {
    let t = (f.max(LO_HZ) / LO_HZ).ln() / (HI_HZ / LO_HZ).ln();
    ((t * BANDS as f32) as usize).min(BANDS - 1)
}

/// A small biquad with its own designs (band-pass and raw coefficients,
/// which the kit's `Biquad` does not offer).
#[derive(Clone, Copy, Debug, Default)]
pub struct Bq {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
    z1: f32,
    z2: f32,
}

impl Bq {
    pub fn raw(b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) -> Bq {
        Bq {
            b0: b0 as f32,
            b1: b1 as f32,
            b2: b2 as f32,
            a1: a1 as f32,
            a2: a2 as f32,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn rbj(sr: f32, f: f32, q: f32) -> (f64, f64, f64) {
        let w = 2.0 * std::f64::consts::PI * (f as f64).clamp(5.0, sr as f64 * 0.49) / sr as f64;
        let (s, c) = w.sin_cos();
        (s / (2.0 * q as f64), c, s)
    }

    pub fn lowpass(sr: f32, f: f32, q: f32) -> Bq {
        let (alpha, c, _) = Self::rbj(sr, f, q);
        let a0 = 1.0 + alpha;
        Bq::raw(
            (1.0 - c) / 2.0 / a0,
            (1.0 - c) / a0,
            (1.0 - c) / 2.0 / a0,
            -2.0 * c / a0,
            (1.0 - alpha) / a0,
        )
    }

    /// Band-pass with 0 dB at the centre.
    pub fn bandpass(sr: f32, f: f32, q: f32) -> Bq {
        let (alpha, c, _) = Self::rbj(sr, f, q);
        let a0 = 1.0 + alpha;
        Bq::raw(
            alpha / a0,
            0.0,
            -alpha / a0,
            -2.0 * c / a0,
            (1.0 - alpha) / a0,
        )
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// The K-weighting filter (two stages) for a sample rate, as in
/// libebur128 (copied from NIRUMASTER's loudness meter).
pub fn k_weighting(sr: f32) -> [Bq; 2] {
    let fs = sr as f64;
    let pi = std::f64::consts::PI;
    let f0 = 1681.974450955533;
    let g = 3.999843853973347;
    let q = 0.7071752369554196;
    let k = (pi * f0 / fs).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Bq::raw(
        (vh + vb * k / q + k * k) / a0,
        2.0 * (k * k - vh) / a0,
        (vh - vb * k / q + k * k) / a0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / q + k * k) / a0,
    );
    let f0 = 38.13547087602444;
    let q = 0.5003270373238773;
    let k = (pi * f0 / fs).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Bq::raw(
        1.0,
        -2.0,
        1.0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / q + k * k) / a0,
    );
    [shelf, hp]
}

/// Loudness (LUFS) of a K-weighted mean square (both channels summed).
pub fn lufs(ms: f64) -> f32 {
    if ms <= 1e-20 {
        -200.0
    } else {
        (-0.691 + 10.0 * ms.log10()) as f32
    }
}

pub fn db_pow(p: f64) -> f32 {
    if p <= 1e-14 {
        FLOOR_DB
    } else {
        (10.0 * p.log10()).max(FLOOR_DB as f64) as f32
    }
}

/// What the analysis found, as published to the registry.
#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub lufs_m: f32,
    pub lufs_s: f32,
    /// Gated long-term loudness (-200 until there was sound).
    pub lufs_long: f32,
    /// Sample peak over 3 s, dBFS.
    pub peak: f32,
    /// Peak to RMS over 3 s, dB.
    pub crest: f32,
    /// Side to mid level, 0 (mono) .. 2.
    pub width: f32,
    /// Stereo correlation -1..1 (1 for mono).
    pub corr: f32,
    /// The same below `LOW_HZ`.
    pub low_corr: f32,
    /// Side to mid below `LOW_HZ`, dB.
    pub low_side: f32,
    pub spec: [f32; BANDS],
    pub spec_long: [f32; BANDS],
    /// Sound in the last analysis.
    pub sound: bool,
}

impl Default for Stats {
    fn default() -> Self {
        Stats {
            lufs_m: -200.0,
            lufs_s: -200.0,
            lufs_long: -200.0,
            peak: FLOOR_DB,
            crest: 0.0,
            width: 0.0,
            corr: 1.0,
            low_corr: 1.0,
            low_side: FLOOR_DB,
            spec: [FLOOR_DB; BANDS],
            spec_long: [FLOOR_DB; BANDS],
            sound: false,
        }
    }
}

/// 100 ms sums.
#[derive(Clone, Copy, Default)]
struct Block {
    k: f64,
    raw: f64,
    peak: f32,
    mm: f64,
    ss: f64,
    lr: f64,
    ll: f64,
    rr: f64,
    low_lr: f64,
    low_ll: f64,
    low_rr: f64,
    low_ss: f64,
    low_mm: f64,
    n: u32,
}

const HISTORY: usize = 30;

pub struct Analyser {
    sr: f32,
    n: usize,
    fft: Fft,
    win: Vec<f32>,
    hist: [Vec<f32>; 2],
    pos: usize,
    buf: Vec<Complex>,
    hop: usize,
    since: usize,
    edges: Vec<(usize, usize, f32)>,
    norm: f32,
    kw: [[Bq; 2]; 2],
    low: [[Bq; 2]; 2],
    cur: Block,
    block_len: u32,
    blocks: [Block; HISTORY],
    nblocks: usize,
    bpos: usize,
    long_e: f64,
    long_n: f64,
    spec_s: [f64; BANDS],
    spec_l: [f64; BANDS],
    spec_l_n: f64,
    pub stats: Stats,
    /// Analyses made (for "new data" checks).
    pub count: u64,
}

impl Analyser {
    pub fn new(sr: f32) -> Self {
        let sr = sr.clamp(8000.0, 768000.0);
        let mut n = 4096;
        while (n as f32) < sr / 48000.0 * 4096.0 * 0.75 {
            n *= 2;
        }
        let res = sr / n as f32;
        let edges = (0..BANDS)
            .map(|i| {
                let k0 = ((band_edge(i) / res).ceil() as usize).min(n / 2);
                let k1 = ((band_edge(i + 1) / res).ceil() as usize).min(n / 2);
                (k0, k1, band_freq(i) / res)
            })
            .collect();
        let kw = k_weighting(sr);
        let lp = Bq::lowpass(sr, LOW_HZ, std::f32::consts::FRAC_1_SQRT_2);
        Analyser {
            sr,
            n,
            fft: Fft::new(n),
            win: hann(n),
            hist: [vec![0.0; n], vec![0.0; n]],
            pos: 0,
            buf: vec![Complex::ZERO; n],
            hop: (sr / RATE_HZ) as usize,
            since: 0,
            edges,
            norm: 16.0 / (1.5 * (n as f32) * (n as f32)),
            kw: [kw, kw],
            low: [[lp, lp], [lp, lp]],
            cur: Block::default(),
            block_len: (sr * 0.1) as u32,
            blocks: [Block::default(); HISTORY],
            nblocks: 0,
            bpos: 0,
            long_e: 0.0,
            long_n: 0.0,
            spec_s: [0.0; BANDS],
            spec_l: [0.0; BANDS],
            spec_l_n: 0.0,
            stats: Stats::default(),
            count: 0,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    /// Feed stereo samples; analyses run every `1 / RATE_HZ` seconds.
    pub fn feed(&mut self, l: &[f32], r: &[f32]) {
        let mask = self.n - 1;
        for (&a, &b) in l.iter().zip(r.iter()) {
            let (a, b) = (
                if a.is_finite() { a } else { 0.0 },
                if b.is_finite() { b } else { 0.0 },
            );
            self.hist[0][self.pos] = a;
            self.hist[1][self.pos] = b;
            self.pos = (self.pos + 1) & mask;
            let ka = {
                let t = self.kw[0][0].tick(a);
                self.kw[0][1].tick(t)
            };
            let kb = {
                let t = self.kw[1][0].tick(b);
                self.kw[1][1].tick(t)
            };
            let la = {
                let t = self.low[0][0].tick(a);
                self.low[0][1].tick(t)
            };
            let lb = {
                let t = self.low[1][0].tick(b);
                self.low[1][1].tick(t)
            };
            let c = &mut self.cur;
            c.k += (ka * ka + kb * kb) as f64;
            let (m, s) = (0.5 * (a + b), 0.5 * (a - b));
            c.raw += (m * m + s * s) as f64;
            c.peak = c.peak.max(a.abs()).max(b.abs());
            c.mm += (m * m) as f64;
            c.ss += (s * s) as f64;
            c.lr += (a * b) as f64;
            c.ll += (a * a) as f64;
            c.rr += (b * b) as f64;
            let (lm, ls) = (0.5 * (la + lb), 0.5 * (la - lb));
            c.low_lr += (la * lb) as f64;
            c.low_ll += (la * la) as f64;
            c.low_rr += (lb * lb) as f64;
            c.low_mm += (lm * lm) as f64;
            c.low_ss += (ls * ls) as f64;
            c.n += 1;
            if c.n >= self.block_len {
                self.end_block();
            }
            self.since += 1;
            if self.since >= self.hop {
                self.since = 0;
                self.analyse();
            }
        }
    }

    fn end_block(&mut self) {
        let b = std::mem::take(&mut self.cur);
        self.blocks[self.bpos] = b;
        self.bpos = (self.bpos + 1) % HISTORY;
        self.nblocks = (self.nblocks + 1).min(HISTORY);
        // Momentary: the last four blocks.
        let last = |k: usize| self.blocks[(self.bpos + HISTORY - 1 - k) % HISTORY];
        let mut e = 0.0;
        let mut n = 0u32;
        for k in 0..self.nblocks.min(4) {
            let b = last(k);
            e += b.k;
            n += b.n;
        }
        let m = if n > 0 { e / n as f64 } else { 0.0 };
        let lm = lufs(m);
        self.stats.lufs_m = lm;
        // Gated long-term level: an energy average of the momentary blocks
        // with sound, about ten seconds long (a plain mean at first).
        if lm > -60.0 {
            self.long_n += 1.0;
            let a = (1.0 / self.long_n).max(0.1 / 10.0);
            self.long_e += a * (m - self.long_e);
            self.stats.lufs_long = lufs(self.long_e);
        }
        // Short-term and the 3 s statistics.
        let mut t = Block::default();
        for k in 0..self.nblocks {
            let b = last(k);
            t.k += b.k;
            t.raw += b.raw;
            t.peak = t.peak.max(b.peak);
            t.mm += b.mm;
            t.ss += b.ss;
            t.lr += b.lr;
            t.ll += b.ll;
            t.rr += b.rr;
            t.low_lr += b.low_lr;
            t.low_ll += b.low_ll;
            t.low_rr += b.low_rr;
            t.low_mm += b.low_mm;
            t.low_ss += b.low_ss;
            t.n += b.n;
        }
        let n = t.n.max(1) as f64;
        let s = &mut self.stats;
        s.lufs_s = lufs(t.k / n);
        s.peak = if t.peak > 1e-6 {
            20.0 * t.peak.log10()
        } else {
            FLOOR_DB
        };
        let rms_db = db_pow(t.raw / n);
        s.crest = if t.peak > 1e-6 {
            (s.peak - rms_db).max(0.0)
        } else {
            0.0
        };
        s.width = if t.mm > 1e-12 {
            ((t.ss / t.mm).sqrt() as f32).min(2.0)
        } else if t.ss > 1e-12 {
            2.0
        } else {
            0.0
        };
        let corr = |lr: f64, ll: f64, rr: f64| {
            if ll * rr > 1e-24 {
                (lr / (ll * rr).sqrt()).clamp(-1.0, 1.0) as f32
            } else {
                1.0
            }
        };
        s.corr = corr(t.lr, t.ll, t.rr);
        s.low_corr = corr(t.low_lr, t.low_ll, t.low_rr);
        s.low_side = if t.low_mm > 1e-14 {
            (10.0 * (t.low_ss / t.low_mm).log10()).clamp(-120.0, 40.0) as f32
        } else if t.low_ss > 1e-14 {
            40.0
        } else {
            FLOOR_DB
        };
    }

    fn analyse(&mut self) {
        let mask = self.n - 1;
        let mut peak = 0.0f32;
        for i in 0..self.n {
            let k = (self.pos + i) & mask;
            let (a, b) = (self.hist[0][k], self.hist[1][k]);
            peak = peak.max(a.abs()).max(b.abs());
            self.buf[i] = Complex::new(a * self.win[i], b * self.win[i]);
        }
        let hop_s = self.hop as f32 / self.sr;
        let a_short = 1.0 - (-hop_s / 0.3).exp() as f64;
        let mut bands = [0.0f64; BANDS];
        if peak > 1e-6 {
            self.fft.forward(&mut self.buf);
            let n = self.n;
            let half = n / 2;
            // Two real signals in one complex FFT: the power of L and R
            // per bin, averaged.
            let pow = |buf: &[Complex], k: usize| -> f32 {
                let z = buf[k];
                let zc = buf[(n - k) % n].conj();
                let l = Complex::new(0.5 * (z.re + zc.re), 0.5 * (z.im + zc.im));
                let r = Complex::new(0.5 * (z.im - zc.im), -0.5 * (z.re - zc.re));
                0.5 * (l.norm_sqr() + r.norm_sqr())
            };
            for (i, &(k0, k1, kc)) in self.edges.iter().enumerate() {
                let p = if k1 > k0 {
                    (k0..k1).map(|k| pow(&self.buf, k)).sum::<f32>()
                } else {
                    let k = (kc.floor() as usize).clamp(1, half - 2);
                    let t = (kc - k as f32).clamp(0.0, 1.0);
                    let a = pow(&self.buf, k);
                    let b = pow(&self.buf, k + 1);
                    a + (b - a) * t
                };
                bands[i] = (p * self.norm) as f64;
            }
        }
        let total: f64 = bands.iter().sum();
        let sound = total > 1e-7;
        for (s, &b) in self.spec_s.iter_mut().zip(bands.iter()) {
            *s += a_short * (b - *s);
        }
        if sound {
            self.spec_l_n += 1.0;
            let a = (1.0 / self.spec_l_n).max(1.0 - (-hop_s / 6.0).exp() as f64);
            for (s, &b) in self.spec_l.iter_mut().zip(bands.iter()) {
                *s += a * (b - *s);
            }
        }
        for i in 0..BANDS {
            self.stats.spec[i] = db_pow(self.spec_s[i]);
            self.stats.spec_long[i] = if self.spec_l_n > 0.0 {
                db_pow(self.spec_l[i])
            } else {
                FLOOR_DB
            };
        }
        self.stats.sound = sound;
        self.count += 1;
    }
}

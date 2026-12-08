//! The analyser run on the mix, on the reference as it plays, and over a
//! whole reference file when it loads: loudness after ITU-R BS.1770-4 /
//! EBU R 128 (momentary, short-term, gated integrated), true peak (4x
//! oversampled), crest factor, stereo correlation and width (also below
//! 150 Hz), and the spectrum in 1/6-octave bands.
//!
//! Everything is allocated in `new`; `process` never allocates.
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::dsp::{Biquad, Shape};
use niruaudio::shared::AtomicF32;

/// 1/6-octave bands from 20 Hz: 60 bands up to about 18 kHz.
pub const BANDS: usize = 60;
/// Values reported below this are "nothing" (LUFS, dB).
pub const FLOOR: f32 = -120.0;
/// Integrated loudness: the absolute gate.
const ABS_GATE: f64 = -70.0;
/// Histogram of block loudness for the gating: 0.05 LU bins from -70 to +10.
const HIST_MIN: f64 = -70.0;
const HIST_STEP: f64 = 0.05;
const HIST_BINS: usize = 1600;
/// The low band for the low-end width.
pub const LOW_HZ: f32 = 150.0;

/// The centre of band `k` (Hz).
pub fn band_hz(k: usize) -> f32 {
    20.0 * 2f32.powf(k as f32 / 6.0)
}

/// Index of the stats in a block of scope slots (`Stats::write`).
pub mod stat {
    pub const MOMENTARY: usize = 0;
    pub const SHORT: usize = 1;
    pub const INTEGRATED: usize = 2;
    pub const TRUE_PEAK: usize = 3;
    pub const PLR: usize = 4;
    pub const CREST: usize = 5;
    pub const CORRELATION: usize = 6;
    pub const WIDTH: usize = 7;
    pub const LOW_WIDTH: usize = 8;
    /// Seconds of sound measured (0: nothing yet).
    pub const SECONDS: usize = 9;
    pub const LEN: usize = 10;
}

/// What an analyser measured, in display units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    /// LUFS (FLOOR when silent).
    pub momentary: f32,
    pub short: f32,
    pub integrated: f32,
    /// dBTP, the highest since the last reset.
    pub true_peak: f32,
    /// Peak to loudness ratio: true peak minus integrated (dB).
    pub plr: f32,
    /// Peak minus RMS over 3 s windows, averaged (dB).
    pub crest: f32,
    /// -1 .. 1.
    pub correlation: f32,
    /// Side energy share of the whole, 0 % (mono) to 100 % (out of phase);
    /// two unrelated channels give 50 %.
    pub width: f32,
    /// The same below 150 Hz.
    pub low_width: f32,
    /// Seconds of sound measured (gated).
    pub seconds: f32,
}

impl Default for Stats {
    fn default() -> Self {
        Stats {
            momentary: FLOOR,
            short: FLOOR,
            integrated: FLOOR,
            true_peak: FLOOR,
            plr: 0.0,
            crest: 0.0,
            correlation: 1.0,
            width: 0.0,
            low_width: 0.0,
            seconds: 0.0,
        }
    }
}

impl Stats {
    pub fn write(&self, slots: &[AtomicF32]) {
        let v = [
            self.momentary,
            self.short,
            self.integrated,
            self.true_peak,
            self.plr,
            self.crest,
            self.correlation,
            self.width,
            self.low_width,
            self.seconds,
        ];
        for (s, x) in slots.iter().zip(v) {
            s.set(x);
        }
    }

    pub fn read(slots: &[AtomicF32]) -> Stats {
        let g = |i: usize| slots.get(i).map(|a| a.get()).unwrap_or(0.0);
        Stats {
            momentary: g(stat::MOMENTARY),
            short: g(stat::SHORT),
            integrated: g(stat::INTEGRATED),
            true_peak: g(stat::TRUE_PEAK),
            plr: g(stat::PLR),
            crest: g(stat::CREST),
            correlation: g(stat::CORRELATION),
            width: g(stat::WIDTH),
            low_width: g(stat::LOW_WIDTH),
            seconds: g(stat::SECONDS),
        }
    }

    /// The best loudness there is: integrated after 3 s of sound, else
    /// short-term, else None.
    pub fn loudness(&self) -> Option<f32> {
        if self.integrated > FLOOR + 1.0 && self.seconds >= 3.0 {
            Some(self.integrated)
        } else if self.short > FLOOR + 1.0 {
            Some(self.short)
        } else {
            None
        }
    }
}

/// A biquad in f64 (the K-weighting's high-pass sits at 38 Hz).
#[derive(Clone, Copy, Default)]
struct Bq64 {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Bq64 {
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The two K-weighting stages for any sample rate (the BS.1770 analog
/// prototypes through the bilinear transform, as libebur128 does).
fn k_weighting(sr: f64) -> (Bq64, Bq64) {
    use std::f64::consts::PI;
    let f0 = 1681.974450955533;
    let g = 3.999843853973347;
    let q = 0.7071752369554196;
    let k = (PI * f0 / sr).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Bq64 {
        b: [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        z: [0.0; 2],
    };
    let f0 = 38.13547087602444;
    let q = 0.5003270373238773;
    let k = (PI * f0 / sr).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Bq64 {
        b: [1.0, -2.0, 1.0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        z: [0.0; 2],
    };
    (shelf, hp)
}

/// Taps per phase of the true-peak interpolator.
const TP_TAPS: usize = 12;

/// The true-peak interpolator: `factor` phases of a windowed sinc.
struct TruePeak {
    factor: usize,
    /// `factor` phases of `TP_TAPS` taps, each phase newest sample first.
    h: Vec<f32>,
    /// Two copies of the history per channel, so a window is contiguous.
    hist: [[f32; 2 * TP_TAPS]; 2],
    pos: usize,
}

impl TruePeak {
    fn new(sr: f32) -> TruePeak {
        // 4x up to 48 kHz, 2x up to 96 kHz, none above (BS.1770-4 annex 2).
        let factor = if sr <= 50_000.0 {
            4
        } else if sr <= 100_000.0 {
            2
        } else {
            1
        };
        let len = factor * TP_TAPS;
        let mut h = vec![0.0f32; len];
        if factor > 1 {
            let centre = (len as f64 - 1.0) / 2.0;
            let mut proto = vec![0.0f64; len];
            for (n, p) in proto.iter_mut().enumerate() {
                let t = (n as f64 - centre) / factor as f64;
                let sinc = if t.abs() < 1e-12 {
                    1.0
                } else {
                    (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t)
                };
                // Blackman window.
                let w = n as f64 / (len as f64 - 1.0);
                let win = 0.42 - 0.5 * (std::f64::consts::TAU * w).cos()
                    + 0.08 * (2.0 * std::f64::consts::TAU * w).cos();
                *p = sinc * win;
            }
            for ph in 0..factor {
                let sum: f64 = (0..TP_TAPS).map(|k| proto[k * factor + ph]).sum();
                for k in 0..TP_TAPS {
                    h[ph * TP_TAPS + k] = (proto[k * factor + ph] / sum) as f32;
                }
            }
        }
        TruePeak {
            factor,
            h,
            hist: [[0.0; 2 * TP_TAPS]; 2],
            pos: 0,
        }
    }

    fn reset(&mut self) {
        self.hist = [[0.0; 2 * TP_TAPS]; 2];
        self.pos = 0;
    }

    /// Push one stereo sample; the largest interpolated magnitude.
    #[inline]
    fn push(&mut self, l: f32, r: f32) -> f32 {
        if self.factor == 1 {
            return l.abs().max(r.abs());
        }
        // Newest first: write backwards.
        self.pos = if self.pos == 0 {
            TP_TAPS - 1
        } else {
            self.pos - 1
        };
        let mut peak = 0.0f32;
        for (c, x) in [l, r].into_iter().enumerate() {
            let hst = &mut self.hist[c];
            hst[self.pos] = x;
            hst[self.pos + TP_TAPS] = x;
            let win = &hst[self.pos..self.pos + TP_TAPS];
            for ph in 0..self.factor {
                let taps = &self.h[ph * TP_TAPS..(ph + 1) * TP_TAPS];
                let mut s = 0.0f32;
                for k in 0..TP_TAPS {
                    s += win[k] * taps[k];
                }
                peak = peak.max(s.abs());
            }
        }
        peak
    }
}

/// One 100 ms sub-block's sums.
#[derive(Clone, Copy, Default)]
struct Sub {
    /// K-weighted energy (sum of both channels' squares).
    k: f64,
    /// Plain energy of both channels.
    e: f64,
    peak: f32,
}

/// Averages for the spectrum, width and crest: exponential (Fast, Slow)
/// or the plain mean of everything since the reset (Song).
#[derive(Clone, Copy)]
struct Avg {
    v: f64,
    n: f64,
}

impl Avg {
    const EMPTY: Avg = Avg { v: 0.0, n: 0.0 };
    #[inline]
    fn add(&mut self, x: f64, alpha: Option<f64>) {
        self.n += 1.0;
        match alpha {
            Some(a) if self.n > 1.0 => self.v += a * (x - self.v),
            _ => self.v += (x - self.v) / self.n,
        }
    }
}

pub struct Analyzer {
    sr: f32,
    k: [(Bq64, Bq64); 2],
    tp: TruePeak,
    /// Low-pass on mid and side for the low-end width.
    low: [Biquad; 2],
    // 100 ms sub-blocks.
    sub_len: usize,
    sub_at: usize,
    cur: Sub,
    ring: [Sub; 30],
    ring_pos: usize,
    ring_count: usize,
    // Gating histogram (block loudness of 400 ms blocks every 100 ms).
    hist_n: Vec<u32>,
    hist_e: Vec<f64>,
    gated_blocks: u32,
    true_peak: f32,
    // Stereo sums for the current sub-block.
    ll: f64,
    rr: f64,
    lr: f64,
    mm: f64,
    ss: f64,
    lmm: f64,
    lss: f64,
    corr: Avg,
    width: Avg,
    low_width: Avg,
    crest: Avg,
    /// Averaging mode (`params::AVG_*`).
    mode: usize,
    // Spectrum of the mid signal.
    fft: Fft,
    n: usize,
    win: Vec<f32>,
    buf: Vec<f32>,
    buf_pos: usize,
    /// Samples in the buffer since a reset (frames start once it is full).
    filled: usize,
    hop_left: usize,
    work: Vec<Complex>,
    /// (bin, band, weight) for the band powers.
    map: Vec<(u32, u16, f32)>,
    bands: [Avg; BANDS],
    frame: [f64; BANDS],
    /// Counts spectrum frames (the display redraws when it moves).
    pub frames: u32,
    pub stats: Stats,
    /// The stats were updated since the caller last looked.
    pub fresh: bool,
}

impl Analyzer {
    pub fn new(sr: f32) -> Analyzer {
        let sr = sr.max(8000.0);
        let kw = k_weighting(sr as f64);
        let mut low = [Biquad::default(); 2];
        for f in low.iter_mut() {
            f.design(Shape::LowPass, sr, LOW_HZ, 0.707, 0.0);
        }
        // About 170 ms of signal per spectrum frame at any rate.
        let n = ((sr * 0.17) as usize).next_power_of_two().max(1024);
        let df = sr / n as f32;
        let mut map = Vec::new();
        for k in 0..BANDS {
            let c = band_hz(k);
            let (lo, hi) = (c * 2f32.powf(-1.0 / 12.0), c * 2f32.powf(1.0 / 12.0));
            if lo >= sr * 0.5 {
                break;
            }
            // Overlap of each bin's span [f - df/2, f + df/2] with the band.
            let first = ((lo / df - 0.5).floor().max(1.0)) as usize;
            let last = ((hi / df + 0.5).ceil() as usize).min(n / 2);
            for b in first..=last {
                let (a, z) = ((b as f32 - 0.5) * df, (b as f32 + 0.5) * df);
                let o = (hi.min(z) - lo.max(a)).max(0.0) / df;
                if o > 0.0 {
                    map.push((b as u32, k as u16, o));
                }
            }
        }
        Analyzer {
            sr,
            k: [kw, kw],
            tp: TruePeak::new(sr),
            low,
            sub_len: ((sr * 0.1).round() as usize).max(1),
            sub_at: 0,
            cur: Sub::default(),
            ring: [Sub::default(); 30],
            ring_pos: 0,
            ring_count: 0,
            hist_n: vec![0; HIST_BINS],
            hist_e: vec![0.0; HIST_BINS],
            gated_blocks: 0,
            true_peak: 0.0,
            ll: 0.0,
            rr: 0.0,
            lr: 0.0,
            mm: 0.0,
            ss: 0.0,
            lmm: 0.0,
            lss: 0.0,
            corr: Avg::EMPTY,
            width: Avg::EMPTY,
            low_width: Avg::EMPTY,
            crest: Avg::EMPTY,
            mode: crate::params::AVG_SLOW,
            fft: Fft::new(n),
            n,
            win: hann(n),
            buf: vec![0.0; n],
            buf_pos: 0,
            filled: 0,
            hop_left: n / 2,
            work: vec![Complex::ZERO; n],
            map,
            bands: [Avg::EMPTY; BANDS],
            frame: [0.0; BANDS],
            frames: 0,
            stats: Stats::default(),
            fresh: false,
        }
    }

    /// Forget everything measured (filter states too).
    pub fn reset(&mut self) {
        for (a, b) in self.k.iter_mut() {
            a.z = [0.0; 2];
            b.z = [0.0; 2];
        }
        self.tp.reset();
        for f in self.low.iter_mut() {
            f.reset();
        }
        self.buf.fill(0.0);
        self.buf_pos = 0;
        self.filled = 0;
        self.hop_left = self.n / 2;
        self.restart();
    }

    /// Start the measurement again (a new pass of the song), keeping the
    /// filter states so nothing jumps.
    pub fn restart(&mut self) {
        self.sub_at = 0;
        self.cur = Sub::default();
        self.ring_pos = 0;
        self.ring_count = 0;
        self.hist_n.fill(0);
        self.hist_e.fill(0.0);
        self.gated_blocks = 0;
        self.true_peak = 0.0;
        self.ll = 0.0;
        self.rr = 0.0;
        self.lr = 0.0;
        self.mm = 0.0;
        self.ss = 0.0;
        self.lmm = 0.0;
        self.lss = 0.0;
        self.corr = Avg::EMPTY;
        self.width = Avg::EMPTY;
        self.low_width = Avg::EMPTY;
        self.crest = Avg::EMPTY;
        self.bands = [Avg::EMPTY; BANDS];
        self.stats = Stats::default();
        self.fresh = true;
    }

    /// Fast, Slow or Song averaging (`params::AVG_*`).
    pub fn set_mode(&mut self, mode: usize) {
        if mode != self.mode {
            self.mode = mode;
            // Song starts its mean from what the faster average holds.
            if mode == crate::params::AVG_SONG {
                for a in self.bands.iter_mut().chain([
                    &mut self.corr,
                    &mut self.width,
                    &mut self.low_width,
                    &mut self.crest,
                ]) {
                    a.n = a.n.min(1.0);
                }
            }
        }
    }

    /// The exponential coefficient for one update every `every` seconds.
    fn alpha(&self, every: f64) -> Option<f64> {
        let tau = match self.mode {
            crate::params::AVG_FAST => 1.0,
            crate::params::AVG_SLOW => 4.0,
            _ => return None,
        };
        Some(1.0 - (-every / tau).exp())
    }

    pub fn fft_len(&self) -> usize {
        self.n
    }

    /// Measure a stereo block.
    pub fn process(&mut self, l: &[f32], r: &[f32]) {
        for (&a, &b) in l.iter().zip(r) {
            let (a, b) = (
                if a.is_finite() { a } else { 0.0 },
                if b.is_finite() { b } else { 0.0 },
            );
            let ka = {
                let (s, h) = &mut self.k[0];
                h.tick(s.tick(a as f64))
            };
            let kb = {
                let (s, h) = &mut self.k[1];
                h.tick(s.tick(b as f64))
            };
            self.cur.k += ka * ka + kb * kb;
            let (a64, b64) = (a as f64, b as f64);
            self.cur.e += a64 * a64 + b64 * b64;
            self.cur.peak = self.cur.peak.max(a.abs()).max(b.abs());
            let tp = self.tp.push(a, b);
            if tp > self.true_peak {
                self.true_peak = tp;
            }
            self.ll += a64 * a64;
            self.rr += b64 * b64;
            self.lr += a64 * b64;
            let (m, s) = (0.5 * (a + b), 0.5 * (a - b));
            self.mm += (m * m) as f64;
            self.ss += (s * s) as f64;
            let (lm, ls) = (self.low[0].tick(m), self.low[1].tick(s));
            self.lmm += (lm * lm) as f64;
            self.lss += (ls * ls) as f64;
            // The spectrum's input.
            self.buf[self.buf_pos] = m;
            self.buf_pos = (self.buf_pos + 1) & (self.n - 1);
            self.filled += 1;
            self.hop_left -= 1;
            if self.hop_left == 0 {
                self.hop_left = self.n / 2;
                if self.filled >= self.n {
                    self.spectrum_frame();
                }
            }
            self.sub_at += 1;
            if self.sub_at == self.sub_len {
                self.sub_at = 0;
                self.end_sub();
            }
        }
    }

    fn spectrum_frame(&mut self) {
        let n = self.n;
        let mut e = 0.0f32;
        for i in 0..n {
            let x = self.buf[(self.buf_pos + i) & (n - 1)];
            e += x * x;
            self.work[i] = Complex::new(x * self.win[i], 0.0);
        }
        // Frames below -70 dBFS do not move the averages.
        if e / n as f32 <= 1e-7 {
            return;
        }
        self.fft.forward(&mut self.work);
        self.frame = [0.0; BANDS];
        // Hann's power gain is 3/8; one-sided spectrum (x2); full scale
        // sine of power 1/2 in a band reads 0 dB... scaled so a sine of
        // amplitude A reads 20 log10(A) - 3 dB (its power).
        let scale = 2.0 / (n as f64 * n as f64 * 0.375);
        for &(b, k, w) in &self.map {
            let p = self.work[b as usize].norm_sqr() as f64;
            self.frame[k as usize] += p * w as f64 * scale;
        }
        let alpha = self.alpha((n / 2) as f64 / self.sr as f64);
        for (a, &p) in self.bands.iter_mut().zip(self.frame.iter()) {
            a.add(p, alpha);
        }
        self.frames = self.frames.wrapping_add(1);
    }

    fn end_sub(&mut self) {
        self.ring[self.ring_pos] = self.cur;
        self.ring_pos = (self.ring_pos + 1) % 30;
        self.ring_count = (self.ring_count + 1).min(30);
        self.cur = Sub::default();
        let lufs = |k: f64, samples: f64| -> f64 {
            if k <= 0.0 {
                FLOOR as f64
            } else {
                -0.691 + 10.0 * (k / samples).log10()
            }
        };
        let sl = self.sub_len as f64;
        let last = |count: usize, ring: &[Sub; 30], pos: usize| {
            let mut s = Sub::default();
            for j in 0..count {
                let x = ring[(pos + 30 - 1 - j) % 30];
                s.k += x.k;
                s.e += x.e;
                s.peak = s.peak.max(x.peak);
            }
            s
        };
        let m4 = last(self.ring_count.min(4), &self.ring, self.ring_pos);
        let s30 = last(self.ring_count, &self.ring, self.ring_pos);
        let momentary = lufs(m4.k, sl * 4.0);
        let short = lufs(s30.k, sl * 30.0);
        // Gating: each 400 ms block (once four sub-blocks exist).
        if self.ring_count >= 4 && momentary > ABS_GATE {
            let bin = (((momentary - HIST_MIN) / HIST_STEP) as usize).min(HIST_BINS - 1);
            self.hist_n[bin] += 1;
            self.hist_e[bin] += m4.k / (sl * 4.0);
            self.gated_blocks += 1;
        }
        let integrated = self.integrated();
        // Crest over the last 3 s (or what there is), when there is sound.
        let alpha = self.alpha(0.1);
        let loud = momentary > ABS_GATE;
        if loud && s30.e > 0.0 {
            let rms = 10.0 * (s30.e / (2.0 * sl * self.ring_count as f64)).log10();
            let pk = 20.0 * (s30.peak.max(1e-9) as f64).log10();
            self.crest.add(pk - rms, alpha);
        }
        // Stereo over this sub-block.
        if loud {
            let den = (self.ll * self.rr).sqrt();
            if den > 1e-12 {
                self.corr.add(self.lr / den, alpha);
            }
            let tot = self.mm + self.ss;
            if tot > 1e-12 {
                self.width.add(self.ss / tot, alpha);
            }
            let ltot = self.lmm + self.lss;
            // Only when the lows carry something (-60 dB under the whole).
            if ltot > 1e-6 * tot && ltot > 1e-12 {
                self.low_width.add(self.lss / ltot, alpha);
            }
        }
        self.ll = 0.0;
        self.rr = 0.0;
        self.lr = 0.0;
        self.mm = 0.0;
        self.ss = 0.0;
        self.lmm = 0.0;
        self.lss = 0.0;
        let tp = if self.true_peak > 0.0 {
            20.0 * self.true_peak.log10()
        } else {
            FLOOR
        };
        let f = |x: f64| x.max(FLOOR as f64) as f32;
        self.stats = Stats {
            momentary: f(momentary),
            short: f(short),
            integrated: f(integrated),
            true_peak: tp,
            plr: if integrated > FLOOR as f64 && tp > FLOOR {
                tp - integrated as f32
            } else {
                0.0
            },
            crest: self.crest.v as f32,
            correlation: if self.corr.n > 0.0 {
                self.corr.v as f32
            } else {
                1.0
            },
            width: 100.0 * self.width.v as f32,
            low_width: 100.0 * self.low_width.v as f32,
            seconds: self.gated_blocks as f32 * 0.1,
        };
        self.fresh = true;
    }

    /// Gated integrated loudness from the histogram (LUFS, FLOOR if none).
    fn integrated(&self) -> f64 {
        if self.gated_blocks == 0 {
            return FLOOR as f64;
        }
        let (mut n, mut e) = (0u64, 0.0f64);
        for (c, s) in self.hist_n.iter().zip(&self.hist_e) {
            n += *c as u64;
            e += s;
        }
        let rel = -0.691 + 10.0 * (e / n as f64).log10() - 10.0;
        let first = (((rel - HIST_MIN) / HIST_STEP).max(0.0) as usize).min(HIST_BINS);
        // The bin that holds the relative gate is split by its mean.
        let (mut n2, mut e2) = (0u64, 0.0f64);
        for b in first..HIST_BINS {
            let c = self.hist_n[b];
            if c == 0 {
                continue;
            }
            let mean = -0.691 + 10.0 * (self.hist_e[b] / c as f64).log10();
            if mean >= rel {
                n2 += c as u64;
                e2 += self.hist_e[b];
            }
        }
        if n2 == 0 {
            return FLOOR as f64;
        }
        -0.691 + 10.0 * (e2 / n2 as f64).log10()
    }

    /// The averaged band powers in dB (FLOOR for bands with nothing).
    pub fn spectrum_db(&self, out: &mut [f32; BANDS]) {
        for (o, a) in out.iter_mut().zip(self.bands.iter()) {
            *o = if a.n > 0.0 && a.v > 1e-14 {
                (10.0 * a.v.log10()) as f32
            } else {
                FLOOR
            };
        }
    }

    pub fn has_spectrum(&self) -> bool {
        self.bands.iter().any(|a| a.n > 0.0)
    }

    /// Write the stats and the spectrum into scope slots.
    pub fn publish(&self, stats: &[AtomicF32], spectrum: &[AtomicF32]) {
        self.stats.write(stats);
        let mut s = [FLOOR; BANDS];
        self.spectrum_db(&mut s);
        for (a, v) in spectrum.iter().zip(s) {
            a.set(v);
        }
    }
}

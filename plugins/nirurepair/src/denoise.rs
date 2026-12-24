//! Spectral noise reduction: a 2048 point STFT (Hann in and out, 75 %
//! overlap; `N` samples of latency at every rate) with a gain per bin from
//! the noise estimate (spectral subtraction of power, smoothed over time
//! and frequency so the leftover noise does not twitter).
//!
//! The noise estimate is a learned profile (Learn on over a part with only
//! noise; the profile is saved with the project) or, before anything was
//! learned, a running minimum per bin that follows a steady noise floor.
use niruaudio::dsp::fft::{hann, Complex, Fft};

pub const N: usize = 2048;
pub const HOP: usize = N / 4;
pub const BINS: usize = N / 2 + 1;
/// Bands the display shows (log spaced, 20 Hz to 20 kHz).
pub const BANDS: usize = 128;
/// The running minimum of the smoothed power sits about this far under
/// the mean of steady noise.
const MIN_BIAS: f32 = 4.0;

/// Per-channel STFT state.
struct Chan {
    fifo: [f32; N],
    ola: [f32; N],
    outq: [f32; HOP],
    pow: Vec<f32>,
    gain: Vec<f32>,
    /// The floor: the minimum of the smoothed power over this window and
    /// the one before (two windows of `win_frames`).
    minp: Vec<f32>,
    min_cur: Vec<f32>,
    min_prev: Vec<f32>,
}

impl Chan {
    fn new() -> Self {
        Chan {
            fifo: [0.0; N],
            ola: [0.0; N],
            outq: [0.0; HOP],
            pow: vec![0.0; BINS],
            gain: vec![1.0; BINS],
            minp: vec![0.0; BINS],
            min_cur: vec![f32::MAX; BINS],
            min_prev: vec![f32::MAX; BINS],
        }
    }
}

/// What a frame needs from the parameters.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// The deepest cut as a gain (1: no reduction).
    pub floor: f32,
    /// The noise estimate times this (a power ratio) is taken away.
    pub over: f32,
    /// 0..1.
    pub smooth: f32,
    pub learning: bool,
    /// De-plosive amount, 0..100.
    pub plosive: f32,
}

pub struct Denoise {
    fft: Fft,
    win: Vec<f32>,
    spec: [Vec<Complex>; 2],
    tmp: Vec<f32>,
    lo_bins: usize,
    hi_bins: usize,
    lo_slow: f32,
    slow_a: f32,
    plosive_rel: f32,
    /// The de-plosive gain on the lows (1: nothing).
    pub plosive: f32,
    /// When set, the next frames use this de-plosive gain instead of the
    /// detector's (NIRUDAW's TAME PLOSIVES skips a pop with 1.0); the
    /// detector's slow average goes on as always. None in the plugin.
    pub plosive_hold: Option<f32>,
    ch: [Chan; 2],
    pos: usize,
    k: usize,
    win_frames: u32,
    win_n: u32,
    /// The learned noise power per bin (when `learned`).
    pub profile: Vec<f32>,
    pub learned: bool,
    /// While learning: the sum of frame powers and the frame count.
    acc: Vec<f64>,
    pub acc_frames: u32,
    /// For the display: input, output and noise per band (power, smoothed).
    pub band_in: [f32; BANDS],
    pub band_out: [f32; BANDS],
    pub band_noise: [f32; BANDS],
    band_lo: [u16; BANDS],
    band_hi: [u16; BANDS],
    /// Per bin, both channels: input, output and noise power.
    disp: [Vec<f32>; 3],
    /// The mean cut of the last frame in dB (0 or less).
    pub cut_db: f32,
    pub frames: u32,
}

impl Denoise {
    pub fn new(sr: f32) -> Self {
        // Two windows of 2 s: the floor follows a change within 4 s, and
        // a note held for less than 2 s is never taken for noise.
        let win_frames = ((2.0 * sr / HOP as f32) as u32).max(4);
        // Each band reads at least one bin (the low bands share them).
        let mut band_lo = [0u16; BANDS];
        let mut band_hi = [0u16; BANDS];
        for b in 0..BANDS {
            let f0 = 20.0 * 1000f32.powf(b as f32 / BANDS as f32);
            let f1 = 20.0 * 1000f32.powf((b + 1) as f32 / BANDS as f32);
            let k0 = ((f0 * N as f32 / sr).round() as usize).clamp(1, BINS - 1);
            let k1 = ((f1 * N as f32 / sr).round() as usize).clamp(k0 + 1, BINS);
            band_lo[b] = k0 as u16;
            band_hi[b] = k1 as u16;
        }
        Denoise {
            fft: Fft::new(N),
            win: hann(N),
            spec: [vec![Complex::ZERO; N], vec![Complex::ZERO; N]],
            tmp: vec![0.0; BINS],
            lo_bins: ((160.0 * N as f32 / sr).round() as usize).max(2),
            hi_bins: ((8000.0 * N as f32 / sr) as usize).min(BINS),
            lo_slow: 0.0,
            slow_a: 1.0 - (-(HOP as f32) / (0.4 * sr)).exp(),
            plosive_rel: 1.0 - (-(HOP as f32) / (0.06 * sr)).exp(),
            plosive: 1.0,
            plosive_hold: None,
            ch: [Chan::new(), Chan::new()],
            pos: 0,
            k: 0,
            win_frames,
            win_n: 0,
            profile: vec![0.0; BINS],
            learned: false,
            acc: vec![0.0; BINS],
            acc_frames: 0,
            band_in: [0.0; BANDS],
            band_out: [0.0; BANDS],
            band_noise: [0.0; BANDS],
            band_lo,
            band_hi,
            disp: [vec![0.0; BINS], vec![0.0; BINS], vec![0.0; BINS]],
            cut_db: 0.0,
            frames: 0,
        }
    }

    pub fn reset(&mut self) {
        for c in self.ch.iter_mut() {
            c.fifo = [0.0; N];
            c.ola = [0.0; N];
            c.outq = [0.0; HOP];
            c.pow.iter_mut().for_each(|p| *p = 0.0);
            c.gain.iter_mut().for_each(|g| *g = 1.0);
            c.minp.iter_mut().for_each(|p| *p = 0.0);
            c.min_cur.iter_mut().for_each(|p| *p = f32::MAX);
            c.min_prev.iter_mut().for_each(|p| *p = f32::MAX);
        }
        self.pos = 0;
        self.k = 0;
        self.win_n = 0;
        self.band_in = [0.0; BANDS];
        self.band_out = [0.0; BANDS];
        self.band_noise = [0.0; BANDS];
        self.lo_slow = 0.0;
        self.plosive = 1.0;
    }

    /// Start learning again from nothing.
    pub fn start_learning(&mut self) {
        self.acc.iter_mut().for_each(|a| *a = 0.0);
        self.acc_frames = 0;
    }

    /// Make what was learned so far the profile (false before the first
    /// frame). No allocation: it runs on the audio thread.
    pub fn take_learned(&mut self) -> bool {
        if self.acc_frames == 0 {
            return false;
        }
        let n = self.acc_frames as f64;
        for (p, a) in self.profile.iter_mut().zip(self.acc.iter()) {
            *p = (*a / n) as f32;
        }
        self.learned = true;
        true
    }

    /// One sample in each channel; returns the sample `N` older, processed,
    /// and the same sample unprocessed.
    #[inline]
    pub fn tick(&mut self, x: [f32; 2], s: &Settings) -> ([f32; 2], [f32; 2]) {
        let mut y = [0.0; 2];
        let mut dry = [0.0; 2];
        for c in 0..2 {
            let ch = &mut self.ch[c];
            dry[c] = ch.fifo[self.pos];
            ch.fifo[self.pos] = x[c];
            y[c] = ch.outq[self.k];
        }
        self.pos = (self.pos + 1) % N;
        self.k += 1;
        if self.k == HOP {
            self.k = 0;
            self.frame(s);
        }
        (y, dry)
    }

    fn frame(&mut self, s: &Settings) {
        // Over time: more smoothing, a longer average of the power.
        let a_pow = 1.0 - 0.7 * s.smooth;
        let a_rel = 1.0 - 0.75 * s.smooth;
        // Over frequency: the power is averaged over 2 w + 1 bins.
        let w = 1 + (2.0 * s.smooth).round() as usize;
        for c in 0..2 {
            let ch = &self.ch[c];
            let spec = &mut self.spec[c];
            for (i, b) in spec.iter_mut().enumerate() {
                *b = Complex::new(ch.fifo[(self.pos + i) % N] * self.win[i], 0.0);
            }
            self.fft.forward(spec);
        }
        // De-plosive: low energy (below `lo_bins`) against the rest, and
        // against its own slow average (a plosive is sudden).
        let mut lo_e = 0.0f32;
        let mut hi_e = 1e-20f32;
        for k in 1..self.hi_bins {
            let p = self.spec[0][k].norm_sqr() + self.spec[1][k].norm_sqr();
            if k < self.lo_bins {
                lo_e += p;
            } else {
                hi_e += p;
            }
        }
        let mut target = 1.0f32;
        self.lo_slow += self.slow_a * (lo_e - self.lo_slow);
        if s.plosive > 0.0 && lo_e > 1e-6 * (N * N) as f32 {
            let ratio = 10.0 * (lo_e / hi_e).log10();
            let onset = 10.0 * (lo_e / (self.lo_slow + 1e-20)).log10();
            let thr = 10.0 - 0.16 * s.plosive;
            let deepest = 6.0 + 0.18 * s.plosive;
            let over = (ratio - thr).max(0.0) * ((onset - 2.0) / 4.0).clamp(0.0, 1.0);
            target = 10f32.powf(-over.min(deepest) / 20.0);
        }
        if let Some(g) = self.plosive_hold {
            self.plosive = g;
        } else {
            self.plosive = if target < self.plosive {
                target
            } else {
                self.plosive + self.plosive_rel * (target - self.plosive)
            };
            if self.plosive > 0.9999 && target == 1.0 {
                self.plosive = 1.0;
            }
        }
        for d in self.disp.iter_mut() {
            d.iter_mut().for_each(|v| *v = 0.0);
        }
        let mut cut = 0.0f32;
        for c in 0..2 {
            let ch = &mut self.ch[c];
            let spec = &mut self.spec[c];
            for k in 0..BINS {
                self.tmp[k] = spec[k].norm_sqr();
                if s.learning {
                    self.acc[k] += 0.5 * self.tmp[k] as f64;
                }
            }
            // The smoothed power: across bins, then over time.
            let mut run = 0.0f32;
            let mut lo = 0usize;
            let mut hi = 0usize;
            for k in 0..BINS {
                let want_hi = (k + w).min(BINS - 1);
                while hi <= want_hi {
                    run += self.tmp[hi];
                    hi += 1;
                }
                let want_lo = k.saturating_sub(w);
                while lo < want_lo {
                    run -= self.tmp[lo];
                    lo += 1;
                }
                let p = run.max(0.0) / (hi - lo) as f32;
                ch.pow[k] += a_pow * (p - ch.pow[k]);
                ch.min_cur[k] = ch.min_cur[k].min(ch.pow[k]);
                ch.minp[k] = ch.min_cur[k].min(ch.min_prev[k]);
            }
            for k in 0..BINS {
                let noise = if self.learned {
                    self.profile[k]
                } else {
                    // The minimum sits under the mean noise.
                    MIN_BIAS * ch.minp[k]
                };
                let p = ch.pow[k].max(1e-30);
                let want = if s.learning || s.floor >= 1.0 {
                    1.0
                } else {
                    (1.0 - noise * s.over / p).max(0.0).sqrt().max(s.floor)
                };
                // Down at once, back up gently.
                let gk = &mut ch.gain[k];
                *gk = if want < *gk {
                    want
                } else {
                    *gk + a_rel * (want - *gk)
                };
                self.disp[2][k] += noise;
            }
            for k in 0..BINS {
                // The plosive cut fades out over the octave above the split.
                let pl = if k < self.lo_bins {
                    self.plosive
                } else if k < 2 * self.lo_bins {
                    let t = (k - self.lo_bins) as f32 / self.lo_bins as f32;
                    self.plosive + t * (1.0 - self.plosive)
                } else {
                    1.0
                };
                let gk = ch.gain[k] * pl;
                self.disp[0][k] += self.tmp[k];
                self.disp[1][k] += self.tmp[k] * gk * gk;
                cut += ch.gain[k];
                spec[k] = scale(spec[k], gk);
                if k > 0 && k < N / 2 {
                    spec[N - k] = scale(spec[N - k], gk);
                }
            }
            self.fft.inverse(spec);
            // Hann in and out at 75 % overlap sums to 1.5.
            let norm = 1.0 / 1.5;
            for i in 0..N {
                ch.ola[i] += spec[i].re * self.win[i] * norm;
            }
            ch.outq.copy_from_slice(&ch.ola[..HOP]);
            ch.ola.copy_within(HOP.., 0);
            ch.ola[N - HOP..].iter_mut().for_each(|v| *v = 0.0);
        }
        if s.learning {
            self.acc_frames += 1;
        }
        self.win_n += 1;
        if self.win_n >= self.win_frames {
            self.win_n = 0;
            for ch in self.ch.iter_mut() {
                std::mem::swap(&mut ch.min_prev, &mut ch.min_cur);
                ch.min_cur.iter_mut().for_each(|p| *p = f32::MAX);
            }
        }
        // The display, in dB per band (a full-scale sine reads about 0 dB).
        let full = (N as f32 / 4.0).powi(2) * 2.0;
        for b in 0..BANDS {
            let (k0, k1) = (self.band_lo[b] as usize, self.band_hi[b] as usize);
            let n = (k1 - k0) as f32;
            let sum = |d: &[f32]| d[k0..k1].iter().sum::<f32>();
            let db = |p: f32| 10.0 * (p / n / full).max(1e-12).log10();
            let (i, o, z) = (
                db(sum(&self.disp[0])),
                db(sum(&self.disp[1])),
                db(sum(&self.disp[2])),
            );
            self.band_in[b] += 0.4 * (i - self.band_in[b]);
            self.band_out[b] += 0.4 * (o - self.band_out[b]);
            self.band_noise[b] += 0.2 * (z - self.band_noise[b]);
        }
        let mean = cut / (2 * BINS) as f32;
        self.cut_db = 20.0 * mean.max(1e-6).log10();
        self.frames = self.frames.wrapping_add(1);
    }
}

#[inline]
fn scale(c: Complex, g: f32) -> Complex {
    Complex::new(c.re * g, c.im * g)
}

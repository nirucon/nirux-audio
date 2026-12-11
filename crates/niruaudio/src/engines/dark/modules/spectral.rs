//! Spectral Freeze (0.16): the sound taken apart into 1025 frequency bins
//! (a 2048-point FFT, 75 % overlap) and put back together, with
//!
//! - A Freeze: how firmly the spectrum is held. 0 follows the input, half
//!   way smears it over a second or two, full holds the sound for ever
//!   (an endless drone of the last moment);
//! - B Blur: smears each bin into its neighbours (pitch turns to a cloud);
//! - C Scatter: random phase, different per side (wide, ghostly);
//! - D Tone: tilts the result dark (left) or bright (right).
//!
//! At A, B and C zero it gives back the input, 2048 samples late (about
//! 43 ms at 48 kHz): the wet sound comes like a short pre-delay. NIRUDARK
//! does not report that as latency, so the dry sound and every other
//! module stay where they are.
use super::{Ctl, Module};
use crate::dsp::fft::{hann, Complex, Fft};
use crate::dsp::Noise;
use crate::engines::dark::util::clear_some;
use std::f32::consts::{PI, TAU};

const N: usize = 2048;
const HOP: usize = N / 4;
const BINS: usize = N / 2 + 1;
/// Hann analysis and synthesis at 75 % overlap add up to 1.5.
const OLA: f32 = 1.0 / 1.5;

struct Channel {
    inp: Vec<f32>,
    out: Vec<f32>,
    pos: usize,
    mag: Vec<f32>,
    phase_in: Vec<f32>,
    phase_out: Vec<f32>,
    noise: Noise,
}

impl Channel {
    fn new(seed: u32) -> Self {
        Channel {
            inp: vec![0.0; N],
            out: vec![0.0; N],
            pos: 0,
            mag: vec![0.0; BINS],
            phase_in: vec![0.0; BINS],
            phase_out: vec![0.0; BINS],
            noise: Noise::new(seed.max(1)),
        }
    }

    fn reset(&mut self) {
        self.pos = 0;
        self.mag.fill(0.0);
        self.phase_in.fill(0.0);
        self.phase_out.fill(0.0);
    }
}

pub struct Spectral {
    fft: Fft,
    win: Vec<f32>,
    buf: Vec<Complex>,
    tmp: Vec<f32>,
    tilt: Vec<f32>,
    tilt_for: f32,
    ch: [Channel; 2],
    filled: usize,
    hold: f32,
    blur: f32,
    scatter: f32,
    /// Level match: the input and the resynthesised power (smoothed over
    /// frames) and the gain in use.
    p_in: f32,
    p_out: f32,
    gain: f32,
}

impl Spectral {
    pub fn new(_sr: f32, seed: u32) -> Self {
        Spectral {
            fft: Fft::new(N),
            win: hann(N),
            buf: vec![Complex::ZERO; N],
            tmp: vec![0.0; BINS],
            tilt: vec![1.0; BINS],
            tilt_for: f32::NAN,
            ch: [
                Channel::new(seed ^ 0x51ec),
                Channel::new(seed.wrapping_mul(747_796_405) ^ 0x2f1d),
            ],
            filled: 0,
            hold: 0.0,
            blur: 0.0,
            scatter: 0.0,
            p_in: 0.0,
            p_out: 0.0,
            gain: 1.0,
        }
    }

    fn frozen(&self) -> bool {
        self.hold > 0.995
    }

    /// One analysis and resynthesis frame for channel `c`.
    fn frame(&mut self, c: usize) {
        let ch = &mut self.ch[c];
        // The input ring, oldest first, windowed.
        for i in 0..N {
            let x = ch.inp[(ch.pos + i) % N];
            self.buf[i] = Complex::new(x * self.win[i], 0.0);
        }
        self.fft.forward(&mut self.buf);
        // Freeze: the held magnitudes follow the input at a rate that
        // falls to nothing as A rises (per frame).
        let follow = (1.0 - self.hold).powi(3);
        let synth = self.hold.max(self.scatter);
        let mut p_in = 0.0f32;
        for k in 0..BINS {
            let z = self.buf[k];
            p_in += z.norm_sqr();
            let m = z.norm_sqr().sqrt();
            let p = z.im.atan2(z.re);
            ch.mag[k] += follow * (m - ch.mag[k]);
            // The phase advance: the input's own (exact resynthesis) or
            // the bin's centre frequency with random scatter.
            let mut d = p - ch.phase_in[k];
            d -= TAU * (d / TAU).round();
            ch.phase_in[k] = p;
            let centre = TAU * (k * HOP) as f32 / N as f32;
            let jitter = self.scatter * PI * ch.noise.next();
            let adv = d + synth * (centre + jitter - d);
            let mut q = ch.phase_out[k] + adv;
            q -= TAU * (q / TAU).round();
            ch.phase_out[k] = q;
        }
        // Blur: neighbouring bins share their energy (a few passes of a
        // three-tap smoother).
        let passes = (self.blur * 12.0).round() as usize;
        self.tmp.copy_from_slice(&ch.mag);
        for _ in 0..passes {
            let mut prev = self.tmp[0];
            for k in 1..BINS - 1 {
                let cur = self.tmp[k];
                self.tmp[k] = 0.25 * prev + 0.5 * cur + 0.25 * self.tmp[k + 1];
                prev = cur;
            }
        }
        let mut p_out = 0.0f32;
        for k in 0..BINS {
            let m = self.tmp[k] * self.tilt[k];
            p_out += m * m;
            self.tmp[k] = m;
        }
        // Keep the level: smearing in time and frequency spreads energy
        // thin, and frames with scattered phases add up as power, not
        // amplitude (about 3 dB less at 75 % overlap). A held spectrum
        // keeps the gain it had, so a frozen drone does not follow the
        // input's level.
        if self.hold < 0.9 {
            let k = 0.05;
            self.p_in += k * (p_in - self.p_in);
            self.p_out += k * (p_out - self.p_out);
            if self.p_in > 1e-9 && self.p_out > 1e-9 {
                let coherent = 1.0 + synth * (1.0 / 0.7 - 1.0);
                let want = ((self.p_in / self.p_out).sqrt() * coherent).clamp(0.25, 4.0);
                self.gain += 0.1 * (want - self.gain);
            }
        }
        for k in 0..BINS {
            let m = self.tmp[k] * self.gain;
            let (s, co) = ch.phase_out[k].sin_cos();
            self.buf[k] = Complex::new(m * co, m * s);
        }
        for k in 1..N / 2 {
            self.buf[N - k] = self.buf[k].conj();
        }
        self.fft.inverse(&mut self.buf);
        // Overlap-add into the output ring (from `pos`, the oldest).
        for i in 0..N {
            let j = (ch.pos + i) % N;
            let y = self.buf[i].re * self.win[i] * OLA;
            if i < N - HOP {
                ch.out[j] += y;
            } else {
                ch.out[j] = y;
            }
        }
    }
}

impl Module for Spectral {
    fn set(&mut self, c: &Ctl) {
        self.hold = c.a;
        self.blur = c.b;
        self.scatter = c.c;
        if (c.d - self.tilt_for).abs() > 1e-3 {
            self.tilt_for = c.d;
            // -3 to +3 dB per octave around 1 kHz-ish (bin 43 at 48 kHz).
            let slope = (c.d - 0.5) * 6.0 / 6.020_6;
            for (k, t) in self.tilt.iter_mut().enumerate() {
                let r = (k.max(1) as f32 / 43.0).max(1.0 / 43.0);
                *t = r.powf(slope).clamp(0.06, 16.0);
            }
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        for i in 0..l.len() {
            for (c, x) in [l[i], r[i]].into_iter().enumerate() {
                let ch = &mut self.ch[c];
                ch.inp[ch.pos] = if x.is_finite() { x } else { 0.0 };
            }
            // The output is read where the next input goes: N samples old.
            let pos = self.ch[0].pos;
            l[i] = self.ch[0].out[pos];
            r[i] = self.ch[1].out[pos];
            self.ch[0].out[pos] = 0.0;
            self.ch[1].out[pos] = 0.0;
            for ch in self.ch.iter_mut() {
                ch.pos = (ch.pos + 1) % N;
            }
            self.filled += 1;
            if self.filled % HOP == 0 {
                self.frame(0);
                self.frame(1);
            }
        }
    }

    fn reset(&mut self) {
        for c in self.ch.iter_mut() {
            c.reset();
        }
        self.filled = 0;
        self.tilt_for = f32::NAN;
        self.p_in = 0.0;
        self.p_out = 0.0;
        self.gain = 1.0;
    }

    fn clear(&mut self, pos: &mut usize, budget: usize) -> bool {
        let [a, b] = &mut self.ch;
        clear_some(
            [
                &mut a.inp[..],
                &mut a.out[..],
                &mut b.inp[..],
                &mut b.out[..],
            ]
            .into_iter(),
            pos,
            budget,
        )
    }

    fn tail(&self) -> f32 {
        if self.frozen() {
            return f32::INFINITY;
        }
        // The frame delay, and what the held spectrum takes to let go.
        let follow = (1.0 - self.hold).powi(3).max(1e-4);
        let frames = (1000f32.ln() / follow).min(2000.0);
        (N as f32 + frames * HOP as f32) / 44100.0
    }
}

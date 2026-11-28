//! The linear phase EQ: the magnitude of the minimum phase design as a
//! symmetric FIR (frequency sampling, Hann window), run with a uniformly
//! partitioned overlap-save convolution. Both channels share one complex
//! FFT (left in the real part, right in the imaginary part: the filter is
//! real, so they stay apart).
//!
//! Latency: the FIR's centre (L/2) plus one partition (B), reported
//! exactly. A new design is made in steps (one per call of `step`, so a
//! knob move never costs one long block) and crossfaded in over one
//! partition.
use crate::eq::{design, EqSettings};
use niruaudio::dsp::fft::{Complex, Fft};

pub struct LinearEq {
    sr: f32,
    /// FIR length and partition size.
    len: usize,
    b: usize,
    parts: usize,
    fft2: Fft,
    fftl: Fft,
    /// The last two blocks of input (overlap-save frame).
    frame: Vec<Complex>,
    fill: usize,
    /// The output block being played.
    out: Vec<Complex>,
    /// Spectra of past frames (ring of `parts`).
    fdl: Vec<Complex>,
    fdl_pos: usize,
    /// Two filter sets: the active one and the one being designed.
    h: [Vec<Complex>; 2],
    active: usize,
    /// The spare set is complete and fades in with the next block.
    ready: bool,
    scratch: Vec<Complex>,
    scratch2: Vec<Complex>,
    work: Vec<Complex>,
    taps: Vec<f32>,
    window: Vec<f32>,
    /// The settings the active (or ready) filter was designed for.
    designed: Option<EqSettings>,
    /// The settings being designed and the step reached.
    target: EqSettings,
    stage: usize,
    busy: bool,
    /// Samples until another design may start (rate limit).
    hold: usize,
}

/// FIR length for a sample rate: 8192 at 44.1 and 48 kHz, more above.
pub fn fir_len(sr: f32) -> usize {
    let k = (sr / 48000.0).ceil().max(1.0) as usize;
    8192 * k.next_power_of_two()
}

/// The latency of the linear phase EQ at `sr`, in samples.
pub fn latency(sr: f32) -> usize {
    let l = fir_len(sr);
    l / 2 + l / 8
}

impl LinearEq {
    pub fn new(sr: f32) -> Self {
        let len = fir_len(sr);
        let b = len / 8;
        let parts = len / b;
        let window = (0..len)
            .map(|n| (0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / len as f64).cos()) as f32)
            .collect();
        let mut s = LinearEq {
            sr,
            len,
            b,
            parts,
            fft2: Fft::new(2 * b),
            fftl: Fft::new(len),
            frame: vec![Complex::ZERO; 2 * b],
            fill: 0,
            out: vec![Complex::ZERO; b],
            fdl: vec![Complex::ZERO; parts * 2 * b],
            fdl_pos: 0,
            h: [
                vec![Complex::ZERO; parts * 2 * b],
                vec![Complex::ZERO; parts * 2 * b],
            ],
            active: 0,
            ready: false,
            scratch: vec![Complex::ZERO; 2 * b],
            scratch2: vec![Complex::ZERO; 2 * b],
            work: vec![Complex::ZERO; len],
            taps: vec![0.0; len],
            window,
            designed: None,
            target: EqSettings::FLAT,
            stage: 0,
            busy: false,
            hold: 0,
        };
        // Start with a complete flat design in the active set.
        s.design_now(&EqSettings::FLAT);
        s
    }

    pub fn latency(&self) -> usize {
        self.len / 2 + self.b
    }

    pub fn reset(&mut self) {
        self.frame.fill(Complex::ZERO);
        self.out.fill(Complex::ZERO);
        self.fdl.fill(Complex::ZERO);
        self.fill = 0;
    }

    /// Design `s` completely into the active set (not for the audio thread
    /// while playing: used at start and when the settings jump).
    pub fn design_now(&mut self, s: &EqSettings) {
        if self.designed == Some(*s) && !self.busy && !self.ready {
            return;
        }
        self.target = *s;
        self.busy = true;
        self.stage = 0;
        while self.busy {
            self.step_design();
        }
        // Make it active at once.
        self.ready = false;
        self.active = 1 - self.active;
        self.designed = Some(*s);
    }

    /// Ask for `s`; does one design step if one is running. Call once per
    /// chunk with the number of samples since the last call.
    pub fn step(&mut self, s: &EqSettings, samples: usize) {
        self.hold = self.hold.saturating_sub(samples);
        if self.busy {
            self.step_design();
            return;
        }
        if self.ready || self.hold > 0 {
            return;
        }
        if self.designed != Some(*s) {
            self.target = *s;
            self.busy = true;
            self.stage = 0;
            // At most about 25 new filters a second while a knob moves.
            self.hold = (self.sr * 0.04) as usize;
            self.step_design();
        }
    }

    fn spare(&self) -> usize {
        1 - self.active
    }

    fn step_design(&mut self) {
        let len = self.len;
        match self.stage {
            0 => {
                // The target magnitude on the FFT grid (zero phase).
                let s = self.target;
                if s.is_flat() {
                    self.taps.fill(0.0);
                    self.taps[len / 2] = 1.0;
                    self.stage = 2;
                    return;
                }
                let (c, g) = design(&s, self.sr);
                let half = len / 2;
                for k in 0..=half {
                    let w = std::f64::consts::TAU * k as f64 / len as f64;
                    let (c1, c2) = (w.cos(), (2.0 * w).cos());
                    let m2: f64 = c.iter().map(|x| x.mag2_cos(c1, c2)).product();
                    let m = (m2.sqrt() * g) as f32;
                    self.work[k] = Complex::new(m, 0.0);
                    if k > 0 && k < half {
                        self.work[len - k] = Complex::new(m, 0.0);
                    }
                }
                self.stage = 1;
            }
            1 => {
                self.fftl.inverse(&mut self.work);
                // Centre at len/2 and window.
                for n in 0..len {
                    let src = (n + len - len / 2) % len;
                    self.taps[n] = self.work[src].re * self.window[n];
                }
                self.stage = 2;
            }
            st => {
                let p = st - 2;
                let b = self.b;
                let spare = self.spare();
                for k in 0..b {
                    self.scratch[k] = Complex::new(self.taps[p * b + k], 0.0);
                }
                for k in b..2 * b {
                    self.scratch[k] = Complex::ZERO;
                }
                self.fft2.forward(&mut self.scratch);
                self.h[spare][p * 2 * b..(p + 1) * 2 * b].copy_from_slice(&self.scratch);
                if p + 1 == self.parts {
                    self.busy = false;
                    self.ready = true;
                    self.designed = Some(self.target);
                } else {
                    self.stage += 1;
                }
            }
        }
    }

    /// One stereo sample in, one out (delayed by `latency`).
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        let b = self.b;
        self.frame[b + self.fill] = Complex::new(l, r);
        let y = self.out[self.fill];
        self.fill += 1;
        if self.fill == b {
            self.fill = 0;
            self.block();
        }
        (y.re, y.im)
    }

    fn convolve(&self, set: usize, dst: &mut [Complex]) {
        let n2 = 2 * self.b;
        dst.fill(Complex::ZERO);
        for p in 0..self.parts {
            let slot = (self.fdl_pos + self.parts - p) % self.parts;
            let x = &self.fdl[slot * n2..(slot + 1) * n2];
            let h = &self.h[set][p * n2..(p + 1) * n2];
            for ((d, a), c) in dst.iter_mut().zip(x).zip(h) {
                d.re += a.re * c.re - a.im * c.im;
                d.im += a.re * c.im + a.im * c.re;
            }
        }
    }

    fn block(&mut self) {
        let b = self.b;
        let n2 = 2 * b;
        self.fdl_pos = (self.fdl_pos + 1) % self.parts;
        let pos = self.fdl_pos;
        self.scratch.copy_from_slice(&self.frame);
        self.fft2.forward(&mut self.scratch);
        self.fdl[pos * n2..(pos + 1) * n2].copy_from_slice(&self.scratch);
        // Slide the frame.
        self.frame.copy_within(b..n2, 0);
        let mut y = std::mem::take(&mut self.scratch);
        self.convolve(self.active, &mut y);
        self.fft2.inverse(&mut y);
        if self.ready {
            let mut y2 = std::mem::take(&mut self.scratch2);
            self.convolve(self.spare(), &mut y2);
            self.fft2.inverse(&mut y2);
            for k in 0..b {
                let t = (k + 1) as f32 / b as f32;
                let (a, c) = (y[b + k], y2[b + k]);
                self.out[k] = Complex::new(a.re + (c.re - a.re) * t, a.im + (c.im - a.im) * t);
            }
            self.scratch2 = y2;
            self.active = self.spare();
            self.ready = false;
        } else {
            self.out.copy_from_slice(&y[b..n2]);
        }
        self.scratch = y;
    }
}

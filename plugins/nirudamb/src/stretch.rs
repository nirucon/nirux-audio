//! Stretch for the Sample source: a Paulstretch-style time stretch (2x to
//! 50x). Each voice reads a window of the sample at the key's pitch,
//! gives every frequency a random phase and overlaps the windows by half,
//! moving through the sample `stretch` times slower than it would play.
//! Left and right share one complex FFT and one phase per bin, so the
//! stereo picture stays where it was.
//!
//! The windows are read straight from the sample, so a note starts at
//! once: nothing waits for input and the plugin reports no latency.
use crate::sampler::SampleData;
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::engines::drone::dsp::Rng;

/// Voices that can stretch at once (the oldest is stolen).
pub const NVOICE: usize = 4;

struct Voice {
    active: bool,
    key: u8,
    gate: bool,
    /// Where the next window starts in the sample (frames).
    pos: f64,
    env: f32,
    vel: f32,
    order: u64,
    /// The overlap-add output: two halves of `w` frames, `at` the read
    /// position in the current half.
    out_l: Vec<f32>,
    out_r: Vec<f32>,
    at: usize,
}

pub struct Stretcher {
    w: usize,
    fft: Fft,
    win: Vec<f32>,
    buf: Vec<Complex>,
    voices: [Voice; NVOICE],
    order: u64,
    rng: Rng,
}

impl Stretcher {
    pub fn new(sr: f32) -> Self {
        // About 170 ms windows: smooth, without washing out the attack.
        let w = ((0.17 * sr) as usize)
            .next_power_of_two()
            .clamp(2048, 32768);
        let voices = std::array::from_fn(|_| Voice {
            active: false,
            key: 0,
            gate: false,
            pos: 0.0,
            env: 0.0,
            vel: 0.0,
            order: 0,
            out_l: vec![0.0; w],
            out_r: vec![0.0; w],
            at: w / 2,
        });
        // A sine window: at half overlap, random-phase frames add up to a
        // steady level.
        let win = hann(w).iter().map(|v| v.max(0.0).sqrt()).collect();
        Stretcher {
            w,
            fft: Fft::new(w),
            win,
            buf: vec![Complex::ZERO; w],
            voices,
            order: 0,
            rng: Rng::new(0x57e7),
        }
    }

    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            v.active = false;
        }
        self.rng = Rng::new(0x57e7);
    }

    pub fn idle(&self) -> bool {
        !self.voices.iter().any(|v| v.active)
    }

    pub fn note_on(&mut self, key: u8, vel: f32, start: f64) {
        self.order += 1;
        let slot = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| {
                let mut best = 0;
                for i in 1..NVOICE {
                    if self.voices[i].order < self.voices[best].order {
                        best = i;
                    }
                }
                best
            });
        let half = self.w / 2;
        let v = &mut self.voices[slot];
        v.active = true;
        v.key = key;
        v.gate = true;
        v.pos = start;
        v.env = 0.0;
        v.vel = vel;
        v.order = self.order;
        v.out_l.fill(0.0);
        v.out_r.fill(0.0);
        // The first window is made at the first sample.
        v.at = half;
    }

    pub fn note_off(&mut self, key: u8) {
        for v in self.voices.iter_mut() {
            if v.active && v.key == key {
                v.gate = false;
            }
        }
    }

    /// Keys held in the stretcher (gate on).
    pub fn held(&self, mut f: impl FnMut(u8, f32)) {
        for v in self.voices.iter().filter(|v| v.active && v.gate) {
            f(v.key, v.vel);
        }
    }

    pub fn release_all(&mut self) {
        for v in self.voices.iter_mut() {
            v.gate = false;
        }
    }

    /// Add the voices into `l`, `r`. `rate_of(key)` is a voice's playback
    /// rate (pitch and sample rate), `att`/`rel` per-sample envelope
    /// steps, `stretch` how many times slower than playback.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        d: &SampleData,
        rate_of: impl Fn(u8) -> f64,
        stretch: f32,
        gain: f32,
        att: f32,
        rel: f32,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let len = d.len();
        if len < 16 {
            return;
        }
        let w = self.w;
        let half = w / 2;
        let n = l.len().min(r.len());
        for vi in 0..NVOICE {
            if !self.voices[vi].active {
                continue;
            }
            let rate = rate_of(self.voices[vi].key);
            let g = gain * (0.25 + 0.75 * self.voices[vi].vel);
            let mut k = 0;
            while k < n {
                if self.voices[vi].at >= half {
                    self.frame(vi, d, rate, stretch);
                }
                let v = &mut self.voices[vi];
                let take = (half - v.at).min(n - k);
                for j in 0..take {
                    if v.gate {
                        v.env = (v.env + att).min(1.0);
                    } else {
                        v.env -= v.env * rel;
                    }
                    let e = v.env * g;
                    l[k + j] += v.out_l[v.at + j] * e;
                    r[k + j] += v.out_r[v.at + j] * e;
                }
                v.at += take;
                k += take;
                if !v.gate && v.env < 1e-5 {
                    v.active = false;
                    break;
                }
            }
        }
    }

    /// The next window for voice `vi`: shift the output by half a window
    /// and add a new random-phase frame.
    fn frame(&mut self, vi: usize, d: &SampleData, rate: f64, stretch: f32) {
        let w = self.w;
        let half = w / 2;
        let len = d.len();
        let lenf = len as f64;
        let v = &mut self.voices[vi];
        // The window, read at the voice's pitch, wrapping around the sample.
        let start = v.pos;
        for i in 0..w {
            let p = (start + i as f64 * rate).rem_euclid(lenf);
            let k = p as usize;
            let f = (p - k as f64) as f32;
            let k1 = if k + 1 >= len { 0 } else { k + 1 };
            let a = d.l[k] + (d.l[k1] - d.l[k]) * f;
            let b = d.r[k] + (d.r[k1] - d.r[k]) * f;
            self.buf[i] = Complex::new(a * self.win[i], b * self.win[i]);
        }
        self.fft.forward(&mut self.buf);
        // One random phase per bin for both sides (see the module notes).
        self.buf[0] = Complex::new(self.buf[0].re, self.buf[0].im);
        for b in 1..half {
            let ph = std::f32::consts::PI * self.rng.bi();
            let (s, c) = ph.sin_cos();
            let rot = Complex::new(c, s);
            self.buf[b] = self.buf[b].mul(rot);
            self.buf[w - b] = self.buf[w - b].mul(rot.conj());
        }
        self.fft.inverse(&mut self.buf);
        // Shift out the half that was played, overlap-add the new frame.
        v.out_l.copy_within(half.., 0);
        v.out_r.copy_within(half.., 0);
        v.out_l[half..].fill(0.0);
        v.out_r[half..].fill(0.0);
        for i in 0..w {
            v.out_l[i] += self.buf[i].re * self.win[i];
            v.out_r[i] += self.buf[i].im * self.win[i];
        }
        v.at = 0;
        // On through the sample, `stretch` times slower than playback.
        v.pos = (v.pos + half as f64 * rate / stretch.max(1.0) as f64).rem_euclid(lenf);
    }
}

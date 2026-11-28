//! The small processors around the model: the noise gate, the amp-style
//! post EQ, the tight and high cut filters, a DC blocker and a delay line.
use crate::params::*;
use niruaudio::dsp::{db_to_gain, time_coef, Biquad, Shape};

/// A noise gate that listens to the guitar before the amp and closes after
/// it (so the amp's amplified hiss is cut too). Hysteresis of 6 dB, a hold
/// time, a fast opening and a gentle close.
#[derive(Clone, Debug)]
pub struct Gate {
    env: f32,
    gain: f32,
    hold: u32,
    open: bool,
    rel_env: f32,
    att: f32,
    rel: f32,
    hold_len: u32,
}

impl Gate {
    pub fn new(sr: f32) -> Gate {
        Gate {
            env: 0.0,
            gain: 1.0,
            hold: 0,
            open: true,
            rel_env: time_coef(sr, 40.0),
            att: time_coef(sr, 0.4),
            rel: time_coef(sr, 70.0),
            hold_len: (0.05 * sr) as u32,
        }
    }

    pub fn reset(&mut self) {
        self.env = 0.0;
        self.gain = 1.0;
        self.open = true;
        self.hold = 0;
    }

    /// Gate gain for each sample of `detect`, written to `gain`.
    pub fn run(&mut self, threshold_db: f32, detect: &[f32], gain: &mut [f32]) {
        if threshold_db <= GATE_OFF + 0.01 {
            self.open = true;
            for g in gain.iter_mut() {
                self.gain += self.att * (1.0 - self.gain);
                *g = self.gain;
            }
            return;
        }
        let open_at = db_to_gain(threshold_db);
        let close_at = open_at * 0.5;
        for (x, g) in detect.iter().zip(gain.iter_mut()) {
            let a = x.abs();
            if a > self.env {
                self.env = a;
            } else {
                self.env += self.rel_env * (a - self.env);
            }
            if self.env > open_at {
                self.open = true;
                self.hold = self.hold_len;
            } else if self.env < close_at {
                if self.hold > 0 {
                    self.hold -= 1;
                } else {
                    self.open = false;
                }
            }
            let target = if self.open { 1.0 } else { 0.0 };
            let k = if target > self.gain {
                self.att
            } else {
                self.rel
            };
            self.gain += k * (target - self.gain);
            if self.gain < 1e-5 && !self.open {
                self.gain = 0.0;
            }
            *g = self.gain;
        }
    }
}

/// Bass, Mid, Treble and Presence after the amp, like the tone controls
/// of an amp's power section.
#[derive(Clone, Debug)]
pub struct Eq {
    f: [Biquad; 4],
    last: [f32; 4],
    sr: f32,
}

impl Eq {
    pub fn new(sr: f32) -> Eq {
        let mut e = Eq {
            f: [Biquad::default(); 4],
            last: [f32::NAN; 4],
            sr,
        };
        e.set([0.0; 4]);
        e
    }

    pub fn set(&mut self, db: [f32; 4]) {
        for (k, d) in db.iter().enumerate() {
            if self.last[k] == *d {
                continue;
            }
            self.last[k] = *d;
            let (shape, f, q) = match k {
                0 => (Shape::LowShelf, 110.0, 0.7),
                1 => (Shape::Peak, 650.0, 0.7),
                2 => (Shape::HighShelf, 2400.0, 0.7),
                _ => (Shape::Peak, 5200.0, 0.8),
            };
            self.f[k].design(shape, self.sr, f, q, *d);
        }
    }

    pub fn flat(&self) -> bool {
        self.last.iter().all(|d| *d == 0.0)
    }

    pub fn reset(&mut self) {
        self.f.iter_mut().for_each(Biquad::reset);
    }

    pub fn run(&mut self, x: &mut [f32]) {
        for v in x.iter_mut() {
            let mut s = *v;
            for f in &mut self.f {
                s = f.tick(s);
            }
            *v = s;
        }
    }

    /// The response in dB at `freq` (for tests).
    pub fn db_at(&self, freq: f32) -> f32 {
        self.f
            .iter()
            .map(|f| niruaudio::dsp::gain_to_db(f.magnitude(self.sr, freq)))
            .sum()
    }
}

/// A 12 dB/octave filter that is off at one end of its range.
#[derive(Clone, Debug)]
pub struct Cut {
    f: Biquad,
    last: f32,
    sr: f32,
    high_pass: bool,
}

impl Cut {
    pub fn new(sr: f32, high_pass: bool) -> Cut {
        Cut {
            f: Biquad::default(),
            last: f32::NAN,
            sr,
            high_pass,
        }
    }

    fn off(&self, freq: f32) -> bool {
        if self.high_pass {
            freq <= TIGHT_OFF + 0.01
        } else {
            freq >= HICUT_OFF - 1.0 || freq >= self.sr * 0.45
        }
    }

    pub fn reset(&mut self) {
        self.f.reset();
    }

    pub fn run(&mut self, freq: f32, x: &mut [f32]) {
        if self.off(freq) {
            if !self.last.is_nan() {
                self.f.reset();
                self.last = f32::NAN;
            }
            return;
        }
        if self.last != freq {
            self.last = freq;
            let shape = if self.high_pass {
                Shape::HighPass
            } else {
                Shape::LowPass
            };
            self.f.design(shape, self.sr, freq, 0.707, 0.0);
        }
        for v in x.iter_mut() {
            *v = self.f.tick(*v);
        }
    }
}

/// Removes the constant offset some models put out.
#[derive(Clone, Copy, Debug)]
pub struct DcBlock {
    x1: f32,
    y1: f32,
    r: f32,
}

impl DcBlock {
    pub fn new(sr: f32) -> DcBlock {
        DcBlock {
            x1: 0.0,
            y1: 0.0,
            r: (-2.0 * std::f32::consts::PI * 8.0 / sr).exp(),
        }
    }

    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }

    pub fn run(&mut self, x: &mut [f32]) {
        for v in x.iter_mut() {
            let y = *v - self.x1 + self.r * self.y1;
            self.x1 = *v;
            self.y1 = if y.abs() < 1e-20 { 0.0 } else { y };
            *v = self.y1;
        }
    }
}

/// A fixed delay (allocated once, set to any length up to its size).
#[derive(Clone, Debug)]
pub struct Delay {
    buf: Vec<f32>,
    pos: usize,
}

impl Delay {
    pub fn new(max: usize) -> Delay {
        Delay {
            buf: vec![0.0; max + 1],
            pos: 0,
        }
    }

    pub fn reset(&mut self) {
        self.buf.fill(0.0);
    }

    pub fn run(&mut self, d: usize, x: &mut [f32]) {
        if d == 0 {
            return;
        }
        let n = self.buf.len();
        let d = d.min(n - 1);
        for v in x.iter_mut() {
            self.buf[self.pos] = *v;
            *v = self.buf[(self.pos + n - d) % n];
            self.pos = (self.pos + 1) % n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eq_bands_do_what_they_say() {
        let mut e = Eq::new(48000.0);
        assert!(e.flat());
        e.set([6.0, 0.0, 0.0, 0.0]);
        assert!((e.db_at(40.0) - 6.0).abs() < 0.6);
        assert!(e.db_at(3000.0).abs() < 0.3);
        e.set([0.0, -6.0, 0.0, 0.0]);
        assert!((e.db_at(650.0) + 6.0).abs() < 0.1);
        e.set([0.0, 0.0, 6.0, 0.0]);
        assert!((e.db_at(12000.0) - 6.0).abs() < 0.5);
        assert!(e.db_at(100.0).abs() < 0.3);
        e.set([0.0, 0.0, 0.0, 5.0]);
        assert!((e.db_at(5200.0) - 5.0).abs() < 0.1);
    }

    #[test]
    fn gate_closes_on_quiet_and_opens_on_loud() {
        let sr = 48000.0;
        let mut g = Gate::new(sr);
        let loud: Vec<f32> = (0..4800).map(|i| 0.3 * (i as f32 * 0.05).sin()).collect();
        let quiet: Vec<f32> = loud.iter().map(|v| v * 0.001).collect();
        let mut gain = vec![0.0; 4800];
        g.run(-50.0, &loud, &mut gain);
        assert!(gain[4799] > 0.99);
        for _ in 0..10 {
            g.run(-50.0, &quiet, &mut gain);
        }
        assert!(gain[4799] < 1e-3, "{}", gain[4799]);
        g.run(-50.0, &loud, &mut gain);
        assert!(gain[200] > 0.9, "opens fast: {}", gain[200]);
        // Off: always open.
        for _ in 0..10 {
            g.run(GATE_OFF, &quiet, &mut gain);
        }
        assert!(gain[4799] > 0.999);
    }

    #[test]
    fn delay_and_dc_block() {
        let mut d = Delay::new(100);
        let mut x: Vec<f32> = (0..50).map(|i| i as f32).collect();
        d.run(7, &mut x);
        assert_eq!(x[7], 0.0);
        assert_eq!(x[20], 13.0);
        let mut dc = DcBlock::new(48000.0);
        let mut y = vec![0.25f32; 48000];
        dc.run(&mut y);
        assert!(y[47999].abs() < 1e-4);
    }
}

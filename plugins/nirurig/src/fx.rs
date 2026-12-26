//! Small effects of the rig's own: the input gate, the room the cab
//! stands in, the tone tilt and the output width.
use niruaudio::dsp::{db_to_gain, Biquad, Shape};

/// A noise gate with hysteresis and hold, one gain for both channels.
pub struct Gate {
    sr: f32,
    env: f32,
    gain: f32,
    open: bool,
    hold: u32,
    att: f32,
    rel: f32,
    env_c: f32,
}

impl Gate {
    pub fn new(sr: f32) -> Gate {
        Gate {
            sr,
            env: 0.0,
            gain: 1.0,
            open: true,
            hold: 0,
            att: 1.0 / (0.0005 * sr),
            rel: 10f32.powf(-500.0 / 20.0 / sr),
            env_c: 1.0 - (-1.0 / (0.004 * sr)).exp(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Gate `x` in place; `thresh_db` at -96 is off.
    pub fn run(&mut self, x: &mut [f32], thresh_db: f32) {
        if thresh_db <= -95.5 {
            self.open = true;
            self.gain = 1.0;
            return;
        }
        let open_at = db_to_gain(thresh_db);
        let close_at = db_to_gain(thresh_db - 6.0);
        let hold = (0.03 * self.sr) as u32;
        for v in x.iter_mut() {
            let e = v.abs();
            self.env += self.env_c * (e - self.env);
            if self.env > open_at {
                self.open = true;
                self.hold = hold;
            } else if self.env < close_at {
                if self.hold > 0 {
                    self.hold -= 1;
                } else {
                    self.open = false;
                }
            }
            // Opening is quick and linear; closing falls in dB (500 dB/s)
            // so the tail through a high-gain amp goes away too.
            if self.open {
                self.gain = (self.gain + self.att).min(1.0);
            } else {
                self.gain *= self.rel;
                if self.gain < 3e-5 {
                    self.gain = 0.0;
                }
            }
            *v *= self.gain;
        }
    }

    pub fn reset(&mut self) {
        self.env = 0.0;
        self.gain = 1.0;
        self.open = true;
        self.hold = 0;
    }
}

/// A small room: early reflections and a short diffuse tail, stereo.
pub struct Room {
    buf: [Vec<f32>; 2],
    pos: usize,
    taps: [[(usize, f32); 7]; 2],
    fdn: [Vec<f32>; 4],
    fpos: [usize; 4],
    flen: [usize; 4],
    fz: [f32; 4],
    damp: f32,
    fb: f32,
    lp: [Biquad; 2],
    pub level: f32,
    quiet: u32,
}

impl Room {
    pub fn new(sr: f32) -> Room {
        let ms = |m: f32| ((m * 0.001 * sr) as usize).max(1);
        let len = ms(60.0);
        let ear_l = [3.1, 5.3, 7.9, 11.2, 13.7, 17.3, 21.1];
        let ear_r = [3.7, 6.1, 8.6, 10.4, 14.9, 18.8, 23.0];
        let mut taps = [[(0usize, 0.0f32); 7]; 2];
        for k in 0..7 {
            let g = 0.62 * 0.8f32.powi(k as i32);
            taps[0][k] = (ms(ear_l[k]), g);
            taps[1][k] = (ms(ear_r[k]), g);
        }
        let flen = [ms(23.3), ms(29.7), ms(36.1), ms(41.9)];
        // About 0.4 s to fall 60 dB at the mean loop length.
        let mean = flen.iter().sum::<usize>() as f32 / 4.0 / sr;
        let fb = 10f32.powf(-3.0 * mean / 0.4);
        let mut lp = [Biquad::default(); 2];
        for b in &mut lp {
            b.design(Shape::LowPass, sr, 6500.0, 0.7, 0.0);
        }
        Room {
            buf: [vec![0.0; len], vec![0.0; len]],
            pos: 0,
            taps,
            fdn: [
                vec![0.0; flen[0]],
                vec![0.0; flen[1]],
                vec![0.0; flen[2]],
                vec![0.0; flen[3]],
            ],
            fpos: [0; 4],
            flen,
            fz: [0.0; 4],
            damp: 1.0 - (-2.0 * std::f32::consts::PI * 4500.0 / sr).exp(),
            fb,
            lp,
            level: 0.0,
            quiet: 0,
        }
    }

    /// Add the room to `l`, `r` at `level` (0..1).
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], level: f32) {
        if level <= 1e-4 && self.quiet > 48000 {
            return;
        }
        let n = self.buf[0].len();
        // The positions wrap by one subtraction (`pos` < n, every tap
        // 1..n-1 back): the same indices as `%` without a division.
        let wrap = |i: usize| if i >= n { i - n } else { i };
        for i in 0..l.len() {
            let x = [l[i], r[i]];
            let mono = 0.5 * (x[0] + x[1]);
            for c in 0..2 {
                self.buf[c][self.pos] = x[c];
            }
            let mut early = [0.0f32; 2];
            for (c, e) in early.iter_mut().enumerate() {
                let buf = &self.buf[c][..n];
                for &(d, g) in &self.taps[c] {
                    *e += buf[wrap(self.pos + n - d.min(n - 1))] * g;
                }
            }
            self.pos = wrap(self.pos + 1);
            // The tail: a four-line feedback delay network (Hadamard).
            let o: [f32; 4] = std::array::from_fn(|k| self.fdn[k][self.fpos[k]]);
            let h = [
                o[0] + o[1] + o[2] + o[3],
                o[0] - o[1] + o[2] - o[3],
                o[0] + o[1] - o[2] - o[3],
                o[0] - o[1] - o[2] + o[3],
            ];
            for k in 0..4 {
                let v = 0.5 * h[k] * self.fb + mono * 0.25;
                self.fz[k] += self.damp * (v - self.fz[k]);
                self.fdn[k][self.fpos[k]] = self.fz[k];
                let p = self.fpos[k] + 1;
                self.fpos[k] = if p >= self.flen[k] {
                    p - self.flen[k]
                } else {
                    p
                };
            }
            let tail = [0.6 * (o[0] + o[2]), 0.6 * (o[1] + o[3])];
            let wl = self.lp[0].tick(early[0] + tail[0]);
            let wr = self.lp[1].tick(early[1] + tail[1]);
            l[i] += level * wl;
            r[i] += level * wr;
            if (wl.abs() + x[0].abs()) < 1e-6 {
                self.quiet = self.quiet.saturating_add(1);
            } else {
                self.quiet = 0;
            }
        }
    }

    pub fn reset(&mut self) {
        for b in &mut self.buf {
            b.fill(0.0);
        }
        for f in &mut self.fdn {
            f.fill(0.0);
        }
        self.fz = [0.0; 4];
        for b in &mut self.lp {
            b.reset();
        }
    }
}

/// A tilt around 800 Hz (-1 darker .. 1 brighter, about 6 dB each way).
pub struct Tilt {
    lo: [Biquad; 2],
    hi: [Biquad; 2],
    sr: f32,
    t: f32,
}

impl Tilt {
    pub fn new(sr: f32) -> Tilt {
        let mut t = Tilt {
            lo: [Biquad::default(); 2],
            hi: [Biquad::default(); 2],
            sr,
            t: f32::NAN,
        };
        t.set(0.0);
        t
    }

    pub fn set(&mut self, t: f32) {
        if (t - self.t).abs() < 1e-4 {
            return;
        }
        self.t = t;
        for c in 0..2 {
            self.lo[c].design(Shape::LowShelf, self.sr, 400.0, 0.6, -6.0 * t);
            self.hi[c].design(Shape::HighShelf, self.sr, 1600.0, 0.6, 6.0 * t);
        }
    }

    pub fn active(&self) -> bool {
        self.t.abs() > 1e-4
    }

    pub fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        if !self.active() {
            return;
        }
        for (c, x) in [l, r].into_iter().enumerate() {
            for v in x.iter_mut() {
                *v = self.hi[c].tick(self.lo[c].tick(*v));
            }
        }
    }

    pub fn reset(&mut self) {
        for b in self.lo.iter_mut().chain(self.hi.iter_mut()) {
            b.reset();
        }
    }
}

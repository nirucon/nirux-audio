//! The playback devices: small speakers in small boxes, each a band, a
//! couple of resonances and its own kind of overdrive, all mono.
//!
//! - Pocket: a transistor pocket radio, a 2 inch speaker; the class-B
//!   output stage adds crossover distortion that is worst on quiet notes.
//! - Phone: the telephone line, 300 Hz to 3.4 kHz, 8 kHz mu-law (G.711
//!   style) companding, a carbon microphone's uneven curve.
//! - Intercom: a boxy wall unit, hard-clipping amplifier.
//! - Megaphone: a horn with two strong peaks and a short throat
//!   reflection, driven into clipping.
//! - Walkie: a handheld radio: a narrow band, a clipping microphone
//!   preamp, and a squelch tail (a burst of noise) when a phrase ends.
//! - TV: an old television's side speaker and its cabinet boom.
//! - Cabinet: a valve radio or jukebox cabinet, warm and wide, with soft,
//!   even-order tube distortion.
//!
//! Size moves every frequency of the device up (smaller) or down
//! (larger); Rattle adds a loose cone's buzz when loud lows push it.
use crate::dsp::*;
use crate::params::*;
use niruaudio::dsp::{db_to_gain, Noise, Shape};

#[derive(Clone, Copy, Debug, Default)]
pub struct SpkCtl {
    pub a: f32,
    pub drive: f32,
    pub rattle: f32,
    /// -1 (larger) .. 1 (smaller).
    pub size: f32,
    /// The squelch noise level (linear, 0 when the noise is off).
    pub noise: f32,
}

/// Level corrections per device (measured, see the tests).
const MAKEUP_DB: [f32; 8] = [0.0, 4.9, 5.1, 4.9, 4.2, 6.0, 2.0, -0.7];

struct Spec {
    hp: f32,
    lp: f32,
    b1: (f32, f32, f32),
    b2: (f32, f32, f32),
    /// Drive range in dB at full Drive.
    drive_db: f32,
}

fn spec(kind: usize) -> Spec {
    match kind {
        S_POCKET => Spec {
            hp: 420.0,
            lp: 4500.0,
            b1: (1100.0, 1.6, 7.0),
            b2: (2800.0, 2.0, 3.0),
            drive_db: 24.0,
        },
        S_PHONE => Spec {
            hp: 300.0,
            lp: 3400.0,
            b1: (1700.0, 1.2, 4.0),
            b2: (800.0, 1.0, -1.5),
            drive_db: 18.0,
        },
        S_INTERCOM => Spec {
            hp: 450.0,
            lp: 3000.0,
            b1: (900.0, 3.5, 6.0),
            b2: (2200.0, 2.0, 4.0),
            drive_db: 26.0,
        },
        S_MEGAPHONE => Spec {
            hp: 550.0,
            lp: 4200.0,
            b1: (1300.0, 2.5, 9.0),
            b2: (2800.0, 3.0, 6.0),
            drive_db: 30.0,
        },
        S_WALKIE => Spec {
            hp: 380.0,
            lp: 2700.0,
            b1: (1500.0, 1.5, 5.0),
            b2: (600.0, 1.0, -2.0),
            drive_db: 28.0,
        },
        S_TV => Spec {
            hp: 180.0,
            lp: 6500.0,
            b1: (3000.0, 1.5, 4.0),
            b2: (220.0, 1.2, 3.0),
            drive_db: 16.0,
        },
        S_CABINET => Spec {
            hp: 75.0,
            lp: 5500.0,
            b1: (140.0, 1.0, 5.0),
            b2: (1000.0, 0.8, -3.0),
            drive_db: 18.0,
        },
        _ => Spec {
            hp: 10.0,
            lp: 20000.0,
            b1: (1000.0, 1.0, 0.0),
            b2: (1000.0, 1.0, 0.0),
            drive_db: 0.0,
        },
    }
}

pub struct Speaker {
    pub kind: usize,
    sr: f32,
    hp: Edge,
    lp: Edge,
    b1: Bell,
    b2: Bell,
    throat: Line,
    throat_d: f32,
    pre: f32,
    post: f32,
    makeup: f32,
    a: f32,
    // Rattle.
    low: Lp1,
    low_env: Env,
    buzz_split: Lp1,
    rattle: f32,
    // Phone: 8 kHz mu-law.
    ph_phase: f32,
    ph_held: f32,
    ph_rate: f32,
    ph_bits: f32,
    ph_aa: Edge,
    ph_post: Edge,
    // Walkie.
    env: Env,
    open: bool,
    quiet_for: usize,
    tail_left: usize,
    tail_len: usize,
    tail_bp: Svf,
    click: f32,
    rng: Noise,
    seed: u32,
    noise: f32,
    pub tx: bool,
    designed: [f32; 2],
}

impl Speaker {
    pub fn new(sr: f32, seed: u32) -> Self {
        let mut s = Speaker {
            kind: S_OFF,
            sr,
            hp: Edge::default(),
            lp: Edge::default(),
            b1: Bell::default(),
            b2: Bell::default(),
            throat: Line::new(((sr * 0.004) as usize).next_power_of_two()),
            throat_d: 1.0,
            pre: 1.0,
            post: 1.0,
            makeup: 1.0,
            a: 0.0,
            low: Lp1::default(),
            low_env: Env::new(sr, 1.0, 40.0),
            buzz_split: Lp1::default(),
            rattle: 0.0,
            ph_phase: 0.0,
            ph_held: 0.0,
            ph_rate: sr,
            ph_bits: 24.0,
            ph_aa: Edge::default(),
            ph_post: Edge::default(),
            env: Env::new(sr, 2.0, 20.0),
            open: false,
            quiet_for: 0,
            tail_left: 0,
            tail_len: (0.17 * sr) as usize,
            tail_bp: Svf::default(),
            click: 0.0,
            rng: Noise::new(seed ^ 0x2468),
            seed,
            noise: 0.0,
            tx: false,
            designed: [-9.0; 2],
        };
        s.buzz_split.set(sr, 1500.0);
        s.tail_bp.set(sr, 2000.0, 0.7);
        s
    }

    pub fn set_kind(&mut self, kind: usize) {
        self.kind = kind;
        self.designed = [-9.0; 2];
        self.reset();
    }

    pub fn reset(&mut self) {
        self.rng = Noise::new(self.seed ^ 0x2468);
        self.hp.reset();
        self.lp.reset();
        self.b1.reset();
        self.b2.reset();
        self.throat.clear();
        self.low.z = 0.0;
        self.low_env.v = 0.0;
        self.buzz_split.z = 0.0;
        self.ph_phase = 0.0;
        self.ph_held = 0.0;
        self.ph_aa.reset();
        self.ph_post.reset();
        self.env.v = 0.0;
        self.open = false;
        self.quiet_for = 0;
        self.tail_left = 0;
        self.tail_bp.reset();
        self.click = 0.0;
        self.tx = false;
    }

    fn update(&mut self, c: &SpkCtl) {
        let sr = self.sr;
        let a = c.a;
        let s = spec(self.kind);
        let scale = (c.size * 0.9).exp2();
        if (a - self.designed[0]).abs() > 0.002 || (c.size - self.designed[1]).abs() > 0.002 {
            self.designed = [a, c.size];
            let top = sr * 0.45;
            let hp = toward(10.0, (s.hp * scale).clamp(20.0, 3000.0), a);
            let lp = toward(
                top.min(21000.0),
                (s.lp * scale).clamp(1000.0f32.min(top), top),
                a,
            );
            let on = if a > 0.0 { 2 } else { 0 };
            self.hp.design(Shape::HighPass, sr, hp, on);
            self.lp.design(Shape::LowPass, sr, lp, on);
            self.b1
                .design(sr, (s.b1.0 * scale).min(top), s.b1.1, s.b1.2 * a);
            self.b2
                .design(sr, (s.b2.0 * scale).min(top), s.b2.1, s.b2.2 * a);
            self.low.set(sr, 250.0 * scale);
            self.throat_d = sr * 0.0006 / scale;
            // The phone line: 8 kHz and 8 bits, sliding in with Amount.
            self.ph_rate = toward(sr, 8000.0, a);
            self.ph_bits = 24.0 - 16.0 * a;
            self.ph_aa
                .design(Shape::LowPass, sr, (self.ph_rate * 0.43).min(top), on);
            self.ph_post
                .design(Shape::LowPass, sr, (self.ph_rate * 0.45).min(top), on);
        }
        self.a = a;
        let d = c.drive * a;
        self.pre = db_to_gain(s.drive_db * d);
        // The drive's level comes back down after the curve.
        self.post = 1.0 / self.pre;
        self.makeup = db_to_gain(MAKEUP_DB[self.kind] * a);
        self.rattle = c.rattle * a;
        self.noise = c.noise;
    }

    #[inline]
    fn curve(&self, x: f32) -> f32 {
        let a = self.a;
        match self.kind {
            S_POCKET => {
                // Crossover distortion, then the supply limit.
                let dz = 0.02 * a;
                let y = if x.abs() <= dz {
                    x * 0.2
                } else {
                    (x.abs() - dz * 0.8).copysign(x)
                };
                tanh_fast(y * 1.2) / 1.2
            }
            S_PHONE => {
                // A carbon microphone: uneven and soft.
                let y = x + 0.15 * a * x.abs() * x;
                tanh_fast(y)
            }
            S_INTERCOM | S_MEGAPHONE | S_WALKIE => {
                let k = if self.kind == S_MEGAPHONE { 0.6 } else { 0.75 };
                // Hard clipping with a slightly rounded corner.
                soft_limit(x, k).clamp(-k - 0.12, k + 0.12)
            }
            S_TV => tanh_fast(x * 1.1) / 1.1,
            S_CABINET => {
                // A valve: soft and asymmetric.
                let y = x + 0.2 * a * x * x;
                tanh_fast(y * 0.9) / 0.9
            }
            _ => x,
        }
    }

    #[inline]
    fn mulaw(x: f32, bits: f32) -> f32 {
        if bits >= 23.9 {
            return x;
        }
        const MU: f32 = 255.0;
        let x = x.clamp(-1.0, 1.0);
        let c = (1.0 + MU * x.abs()).ln() / (1.0 + MU).ln();
        let steps = (bits - 1.0).exp2();
        let q = (c * steps).round() / steps;
        (((1.0 + MU).powf(q) - 1.0) / MU).copysign(x)
    }

    /// Process a sub-block in place; the output is mono on both sides.
    pub fn process(&mut self, c: &SpkCtl, l: &mut [f32], r: &mut [f32]) {
        if self.kind == S_OFF {
            return;
        }
        self.update(c);
        let walkie = self.kind == S_WALKIE;
        let phone = self.kind == S_PHONE;
        let mega = self.kind == S_MEGAPHONE;
        let step = self.ph_rate / self.sr;
        for i in 0..l.len() {
            let mut x = 0.5 * (l[i] + r[i]);
            let x_in = x;
            if walkie {
                self.squelch_logic(x);
                if !self.open && self.tail_left == 0 {
                    // The squelch is shut.
                    x *= 1.0 - self.a;
                }
            }
            x = self.hp.tick(x);
            let d = x * self.pre;
            let mut y = (d + (self.curve(d) - d) * self.a) * self.post;
            if phone {
                // The line's filters before and after the converter.
                y = self.lp.tick(y);
                y = self.ph_aa.tick(y);
                self.ph_phase += step;
                if self.ph_phase >= 1.0 || step >= 0.99 {
                    self.ph_phase -= self.ph_phase.floor();
                    self.ph_held = Self::mulaw(y, self.ph_bits);
                }
                y = self.ph_post.tick(self.ph_held);
            }
            if mega {
                self.throat.push(y);
                y += 0.35 * self.a * self.throat.read(self.throat_d);
            }
            y = self.b1.tick(y);
            y = self.b2.tick(y);
            if !phone {
                y = self.lp.tick(y);
            }
            if self.rattle > 0.0 {
                // The cone is pushed by the lows the box cannot play.
                let lo = self.low.tick(x_in);
                let e = self.low_env.tick(lo);
                let over = (e - 0.12).max(0.0);
                let b = tanh_fast(lo * 8.0 + y * 20.0);
                let fizz = b - self.buzz_split.tick(b);
                y += self.rattle * over * 1.5 * fizz;
            }
            y *= self.makeup;
            if walkie {
                y += self.walkie_noise();
            }
            l[i] = y;
            r[i] = y;
        }
    }

    /// The walkie's transmit state from the input level.
    #[inline]
    fn squelch_logic(&mut self, x: f32) {
        let e = self.env.tick(x);
        if e > 0.01 {
            if !self.open {
                self.open = true;
                self.click = 0.25;
            }
            self.quiet_for = 0;
        } else if self.open {
            self.quiet_for += 1;
            if self.quiet_for > (0.12 * self.sr) as usize {
                self.open = false;
                self.tail_left = self.tail_len;
            }
        }
        self.tx = self.open || self.tail_left > 0;
    }

    /// The carrier hiss while open, the click at the start and the burst
    /// of noise when the squelch closes.
    #[inline]
    fn walkie_noise(&mut self) -> f32 {
        if self.noise <= 0.0 {
            self.tail_left = self.tail_left.saturating_sub(1);
            return 0.0;
        }
        let w = self.rng.next();
        let mut y = 0.0;
        if self.open {
            y += 0.004 * w;
        }
        if self.click > 0.0 {
            y += self.click * w.signum();
            self.click *= 0.9;
            if self.click < 1e-3 {
                self.click = 0.0;
            }
        }
        if self.tail_left > 0 {
            let t = self.tail_left as f32 / self.tail_len as f32;
            y += 0.25 * t.sqrt() * self.tail_bp.bp(w);
            self.tail_left -= 1;
        }
        y * self.noise * self.a
    }
}

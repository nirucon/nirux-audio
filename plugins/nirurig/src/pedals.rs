//! The pedals. A slot holds one `Pedal` with the state of every kind it
//! can be (nothing is allocated when the type changes; the freeze buffer
//! is allocated once). `prepare` reads the four knobs (0..100) once per
//! block; `tick` runs one sample at the slot's rate (oversampled before
//! the amp, the host rate in the loop).
use crate::amp::{soft, Adaa, Hp1, Lp1};
use crate::params::Kind;
use niruaudio::dsp::{db_to_gain, Biquad, Shape};

/// The longest freeze grain, seconds.
const FREEZE_SECONDS: f32 = 0.4;

#[derive(Clone, Copy, Debug, Default)]
struct Env {
    v: f32,
    a: f32,
    r: f32,
}

impl Env {
    fn set(&mut self, sr: f32, att_ms: f32, rel_ms: f32) {
        self.a = 1.0 - (-1.0 / (att_ms.max(0.01) * 0.001 * sr)).exp();
        self.r = 1.0 - (-1.0 / (rel_ms.max(0.01) * 0.001 * sr)).exp();
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let e = x.abs();
        let c = if e > self.v { self.a } else { self.r };
        self.v += c * (e - self.v);
        self.v
    }
}

/// A gain that follows its target per sample.
#[derive(Clone, Copy, Debug, Default)]
struct Smooth {
    v: f32,
    t: f32,
    k: f32,
}

impl Smooth {
    #[inline]
    fn next(&mut self) -> f32 {
        self.v += self.k * (self.t - self.v);
        self.v
    }
}

pub struct Pedal {
    sr: f32,
    kind: Kind,
    knobs: [f32; 4],
    on: bool,
    /// Fades the pedal in and out on its switch (no click).
    wet: Smooth,
    started: bool,
    // Shared building blocks.
    hp: [Hp1; 2],
    lp: [Lp1; 3],
    bq: [Biquad; 4],
    gain: Smooth,
    level: Smooth,
    env: Env,
    env2: Env,
    // Anti-aliased clippers.
    ad: [Adaa; 2],
    // Fuzz bias and octave flip-flop.
    bias: f32,
    flip: f32,
    last: f32,
    // Compressor.
    thresh: f32,
    ratio: f32,
    blend: f32,
    // Swell.
    swell: f32,
    swell_up: f32,
    swell_down: f32,
    armed: bool,
    sense: f32,
    // Freeze.
    buf: Vec<f32>,
    wpos: usize,
    grain: usize,
    held: bool,
    reads: [f32; 2],
    fade: f32,
    hold_gain: f32,
    hold_rise: f32,
    dry: f32,
    quiet: u32,
    /// The synth pedals (1.2).
    syn: crate::synth::Synth,
    /// HOWL (1.4): the filter's state, Q and how much of the lows pass.
    wic: [f32; 2],
    wq: f32,
    wlow: f32,
}

impl Pedal {
    /// A pedal at `sr`; `max_sr` sizes the freeze buffer for the highest
    /// rate it will run at (`set_rate` then never allocates).
    pub fn new(sr: f32, max_sr: f32) -> Pedal {
        let len = (FREEZE_SECONDS * max_sr.max(sr)) as usize + 4;
        let k = 1.0 - (-1.0 / (0.01 * sr)).exp();
        Pedal {
            sr,
            kind: Kind::Empty,
            knobs: [-1.0; 4],
            on: false,
            wet: Smooth {
                v: 0.0,
                t: 0.0,
                k: 1.0 - (-1.0 / (0.008 * sr)).exp(),
            },
            started: false,
            hp: [Hp1::default(); 2],
            lp: [Lp1::default(); 3],
            bq: [Biquad::default(); 4],
            gain: Smooth { v: 1.0, t: 1.0, k },
            level: Smooth { v: 1.0, t: 1.0, k },
            env: Env::default(),
            env2: Env::default(),
            ad: [Adaa::default(); 2],
            bias: 0.0,
            flip: 1.0,
            last: 0.0,
            thresh: 1.0,
            ratio: 4.0,
            blend: 0.0,
            swell: 0.0,
            swell_up: 0.0,
            swell_down: 0.0,
            armed: true,
            sense: 0.01,
            buf: vec![0.0; len],
            wpos: 0,
            grain: len / 2,
            held: false,
            reads: [0.0, 0.5],
            fade: 0.0,
            hold_gain: 0.0,
            hold_rise: 0.0,
            dry: 1.0,
            quiet: 0,
            syn: crate::synth::Synth::new(sr),
            wic: [0.0; 2],
            wq: 4.0,
            wlow: 0.3,
        }
    }

    /// Run at another rate (the quality switch): the state starts over.
    pub fn set_rate(&mut self, sr: f32) {
        if (sr - self.sr).abs() < 1.0 {
            return;
        }
        self.sr = sr;
        let k = 1.0 - (-1.0 / (0.01 * sr)).exp();
        self.gain.k = k;
        self.level.k = k;
        self.wet.k = 1.0 - (-1.0 / (0.008 * sr)).exp();
        self.knobs = [-1.0; 4];
        self.started = false;
        self.syn.set_rate(sr);
        self.reset();
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// LATTICE's tempo sync (1.3; see `Synth::set_step_sync`).
    pub fn set_sync(&mut self, hz: Option<f32>, phase: Option<f32>) {
        if self.kind == Kind::StepFilter {
            self.syn.set_step_sync(hz, phase);
        }
    }

    /// HALO's DC blocker (1.3): on when a NAM capture plays before this
    /// slot.
    pub fn set_dc_block(&mut self, on: bool) {
        self.syn.set_dc_block(on);
    }

    /// Off and fully faded: `tick` would pass every sample through and
    /// change nothing, so it may be skipped.
    #[inline]
    pub fn idle(&self) -> bool {
        !self.on && self.wet.v == 0.0
    }

    /// Whether the pedal does anything now (on, or fading out).
    pub fn active(&self) -> bool {
        self.kind != Kind::Empty && (self.on || self.wet.v > 1e-4)
    }

    /// Read the slot's settings (once per block).
    pub fn prepare(&mut self, kind: Kind, on: bool, k: [f32; 4]) {
        let first = !self.started;
        self.started = true;
        self.on = on && kind != Kind::Empty;
        self.wet.t = if self.on { 1.0 } else { 0.0 };
        if first {
            self.wet.v = self.wet.t;
        }
        if kind != self.kind {
            self.kind = kind;
            self.knobs = [-1.0; 4];
            self.reset();
        }
        if k == self.knobs {
            return;
        }
        self.knobs = k;
        let sr = self.sr;
        let [a, b, c, d] = k.map(|v| (v / 100.0).clamp(0.0, 1.0));
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let snap = first;
        let set = |s: &mut Smooth, v: f32| {
            s.t = v;
            if snap {
                s.v = v;
            }
        };
        match kind {
            Kind::Empty => {}
            Kind::Overdrive => {
                // A mid hump: only above ~720 Hz is clipped, the lows pass.
                self.hp[0].set(sr, 720.0);
                self.hp[1].set(sr, 20.0 + 380.0 * d * d);
                set(&mut self.gain, db_to_gain(6.0 + 38.0 * a));
                self.lp[0].set(sr, 700.0 + 5200.0 * b * b);
                self.lp[1].set(sr, 9000.0);
                set(&mut self.level, db_to_gain(-24.0 + 30.0 * c));
            }
            Kind::Distortion => {
                self.hp[0].set(sr, 20.0 + 400.0 * d * d);
                let g = db_to_gain(12.0 + 48.0 * a);
                set(&mut self.gain, g);
                // The op-amp's bandwidth falls as its gain rises.
                self.lp[0].set(sr, (1.2e6 / g).clamp(2500.0, 20000.0));
                // The FILTER knob turns down the highs (clockwise darker).
                self.lp[1].set(sr, 16000.0 * (1.0 - b).powf(2.2) + 450.0);
                set(&mut self.level, db_to_gain(-30.0 + 32.0 * c));
            }
            Kind::Fuzz => {
                self.hp[0].set(sr, 60.0);
                set(&mut self.gain, db_to_gain(14.0 + 40.0 * a));
                self.lp[0].set(sr, 900.0 + 7000.0 * b * b);
                self.lp[1].set(sr, 8000.0);
                self.lp[2].set(sr, 20.0);
                // Low bias starves the transistor: gating, sputter.
                self.bias = -0.6 + 0.9 * d;
                set(&mut self.level, db_to_gain(-30.0 + 30.0 * c));
            }
            Kind::Chainsaw => {
                self.hp[0].set(sr, 90.0);
                set(&mut self.gain, db_to_gain(18.0 + 40.0 * a));
                // Pre-emphasis into the clipper, then the two EQ knobs.
                self.bq[0].design(Shape::Peak, sr, 1000.0, 0.7, 9.0);
                self.bq[1].design(Shape::Peak, sr, 95.0, 0.9, -12.0 + 26.0 * b);
                self.bq[2].design(Shape::Peak, sr, 1450.0, 1.0, -12.0 + 26.0 * c);
                self.bq[3].design(Shape::LowPass, sr, 6500.0, q, 0.0);
                self.lp[0].set(sr, 9000.0);
                set(&mut self.level, db_to_gain(-34.0 + 30.0 * d));
            }
            Kind::DoomFuzz => {
                self.hp[0].set(sr, 40.0);
                self.hp[1].set(sr, 120.0);
                set(&mut self.gain, db_to_gain(20.0 + 26.0 * a));
                // Tone: low-pass and high-pass blended; Mids sets the scoop.
                self.lp[0].set(sr, 450.0);
                self.lp[1].set(sr, 1100.0);
                self.lp[2].set(sr, 7000.0);
                self.blend = b;
                self.bq[0].design(Shape::Peak, sr, 750.0, 0.6, -10.0 + 14.0 * d);
                set(&mut self.level, db_to_gain(-30.0 + 28.0 * c));
            }
            Kind::Octave => {
                self.lp[0].set(sr, 300.0);
                self.lp[1].set(sr, 600.0 + 7000.0 * d * d);
                self.hp[0].set(sr, 200.0);
                self.hp[1].set(sr, 30.0);
                self.env.set(sr, 3.0, 60.0);
                set(&mut self.gain, a * 1.4);
                set(&mut self.level, b * 1.2);
                self.dry = c;
            }
            Kind::Boost => {
                set(&mut self.gain, db_to_gain(20.0 * a));
                self.bq[0].design(Shape::LowShelf, sr, 120.0, 0.7, -12.0 + 24.0 * b);
                self.bq[1].design(Shape::HighShelf, sr, 3000.0, 0.7, -12.0 + 24.0 * c);
                self.bq[2].design(Shape::Peak, sr, 800.0, 0.8, -12.0 + 24.0 * d);
            }
            Kind::Compressor => {
                self.thresh = db_to_gain(-6.0 - 40.0 * a);
                self.ratio = 3.0 + 9.0 * a;
                self.env.set(sr, 0.5 + 40.0 * b * b, 180.0);
                set(&mut self.level, db_to_gain(-6.0 + 24.0 * c));
                self.blend = d;
            }
            Kind::Swell => {
                self.swell_up = 1.0 / ((20.0 + 1980.0 * a * a) * 0.001 * sr);
                self.sense = db_to_gain(-70.0 + 50.0 * (1.0 - b));
                set(&mut self.level, db_to_gain(-12.0 + 18.0 * c));
                self.swell_down = 1.0 / ((20.0 + 980.0 * d) * 0.001 * sr);
                self.env.set(sr, 1.0, 30.0);
                self.env2.set(sr, 15.0, 120.0);
            }
            Kind::Freeze => {
                set(&mut self.level, db_to_gain(-24.0 + 30.0 * a));
                self.sense = db_to_gain(-60.0 + 45.0 * (1.0 - b));
                self.hold_rise = 1.0 / ((5.0 + 1500.0 * c * c) * 0.001 * sr);
                self.dry = d;
                self.env.set(sr, 1.0, 40.0);
                self.env2.set(sr, 20.0, 150.0);
            }
            Kind::EnvFilter | Kind::StepFilter | Kind::RingMod | Kind::SquareSynth => {
                self.syn.prepare(kind, [a, b, c, d], snap);
            }
            Kind::Wah => {
                // The pedal's position glides (10 ms): an expression
                // pedal's steps never zipper.
                set(&mut self.gain, a);
                self.wq = crate::params::wah_q(b * 100.0);
                set(
                    &mut self.level,
                    db_to_gain(crate::params::wah_level_db(c * 100.0)),
                );
                self.wlow = d;
            }
            // Chorus, flanger, phaser and tremolo run in the loop on the
            // shared modulation engine (`engine.rs`), the time pedals and
            // the NAM pedal in their own slots, not here.
            _ => {}
        }
    }

    pub fn reset(&mut self) {
        for h in &mut self.hp {
            h.reset();
        }
        for l in &mut self.lp {
            l.reset();
        }
        for b in &mut self.bq {
            b.reset();
        }
        self.env.v = 0.0;
        self.env2.v = 0.0;
        for a in &mut self.ad {
            a.reset();
        }
        self.flip = 1.0;
        self.last = 0.0;
        self.swell = 0.0;
        self.armed = true;
        self.held = false;
        self.hold_gain = 0.0;
        self.quiet = 0;
        self.wpos = 0;
        self.buf.fill(0.0);
        self.syn.reset();
        self.wic = [0.0; 2];
    }

    /// One sample.
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let w = self.wet.next();
        if w <= 1e-5 && !self.on {
            return x;
        }
        let y = self.run(x);
        x + w * (y - x)
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        match self.kind {
            Kind::Empty => x,
            Kind::Overdrive => {
                let t = self.hp[1].tick(x);
                let hi = self.hp[0].tick(t);
                let g = self.gain.next();
                // The diodes in the feedback loop: soft, symmetric.
                let c = 0.5 * self.ad[0].soft(2.0 * hi * g);
                let y = self.lp[0].tick(t * 0.6 + c);
                self.lp[1].tick(y) * self.level.next()
            }
            Kind::Distortion => {
                let v = self.hp[0].tick(x) * self.gain.next();
                let v = self.lp[0].tick(v);
                // Silicon diodes to ground: a firm knee, then a softer one.
                let c = 1.25 * self.ad[0].asym(1.4 * v, 0.8, 0.8);
                self.lp[1].tick(c) * self.level.next()
            }
            Kind::Fuzz => {
                let v = self.hp[0].tick(x) * self.gain.next();
                // Two transistors: asymmetric, the bias shifts with the
                // signal (a fat, wooly attack and decay).
                let e = self.lp[2].tick(v.abs());
                let b = self.bias - 0.15 * e.min(2.0);
                let y = self.ad[0].asym(v + b, 0.45, 1.3) - crate::amp::asym(b, 0.45, 1.3);
                let y = self.lp[0].tick(y * 1.6);
                self.lp[1].tick(y) * self.level.next()
            }
            Kind::Chainsaw => {
                let v = self.hp[0].tick(x);
                let v = self.bq[0].tick(v) * self.gain.next();
                // Two clipping stages, the second harder.
                let v = self.ad[0].soft(v);
                let v = self.ad[1].soft(2.5 * v);
                let v = self.bq[1].tick(v);
                let v = self.bq[2].tick(v);
                let v = self.bq[3].tick(v);
                self.lp[0].tick(v) * self.level.next()
            }
            Kind::DoomFuzz => {
                let v = self.hp[0].tick(x) * self.gain.next();
                let v = self.ad[0].soft(v);
                let v = self.hp[1].tick(v) * 12.0;
                let v = self.ad[1].soft(v);
                // The tone control: low-pass and high-pass blended.
                let lo = self.lp[0].tick(v);
                let hi = v - self.lp[1].tick(v);
                let t = self.blend;
                let v = lo * (1.0 - t) * 1.5 + hi * t * 1.8;
                let v = self.bq[0].tick(v);
                self.lp[2].tick(v) * self.level.next()
            }
            Kind::Octave => {
                // Down: a flip-flop clocked by the low-passed signal's
                // rising zero crossings, shaped by the input's envelope.
                let l = self.lp[0].tick(x);
                if self.last <= 0.0 && l > 0.0 {
                    self.flip = -self.flip;
                }
                self.last = l;
                let e = self.env.tick(x);
                let sub = self.flip * e * self.gain.next();
                // Up: a full-wave rectifier.
                let up = self.hp[0].tick(x).abs() * 2.0;
                let up = self.hp[1].tick(up);
                let w = sub + up * self.level.next() + x * self.dry;
                self.lp[1].tick(w)
            }
            Kind::Boost => {
                let v = x * self.gain.next();
                let v = self.bq[0].tick(v);
                let v = self.bq[1].tick(v);
                let v = self.bq[2].tick(v);
                // A boost that never clips hard.
                if v.abs() > 1.5 {
                    1.5 * soft(v / 1.5)
                } else {
                    v
                }
            }
            Kind::Compressor => {
                let e = self.env.tick(x).max(1e-6);
                let g = if e > self.thresh {
                    (self.thresh / e).powf(1.0 - 1.0 / self.ratio)
                } else {
                    1.0
                };
                let c = x * g * self.level.next();
                c * (1.0 - self.blend) + x * self.blend
            }
            Kind::Swell => {
                let fast = self.env.tick(x);
                let slow = self.env2.tick(x);
                // A new note: the fast envelope leaps over the slow one.
                if self.armed && fast > self.sense && fast > slow * 2.0 {
                    self.swell = 0.0;
                    self.armed = false;
                }
                if fast < self.sense * 0.5 {
                    self.armed = true;
                    self.swell = (self.swell - self.swell_down).max(0.0);
                } else if !self.armed {
                    self.swell = (self.swell + self.swell_up).min(1.0);
                }
                let s = self.swell;
                x * s * s * self.level.next()
            }
            Kind::Freeze => self.freeze(x),
            k @ (Kind::EnvFilter | Kind::StepFilter | Kind::RingMod | Kind::SquareSynth) => {
                self.syn.run(k, x)
            }
            Kind::Wah => self.wah(x),
            _ => x,
        }
    }

    /// HOWL: a resonant band-pass (a state variable filter in the
    /// topology preserving form) swept 350 Hz to 2.2 kHz, over some of the
    /// low-pass (the lows a wah lets through under its peak).
    #[inline]
    fn wah(&mut self, x: f32) -> f32 {
        let pos = self.gain.next();
        let f = 350.0 * (2200.0f32 / 350.0).powf(pos);
        // tan(pi f / sr) by its series (pi f / sr stays under 0.15).
        let w = std::f32::consts::PI * f / self.sr;
        let w2 = w * w;
        let g = w * (1.0 + w2 * (1.0 / 3.0 + w2 * (2.0 / 15.0)));
        let k = 1.0 / self.wq;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.wic[1];
        let v1 = a1 * self.wic[0] + a2 * v3;
        let v2 = self.wic[1] + a2 * self.wic[0] + a3 * v3;
        self.wic[0] = 2.0 * v1 - self.wic[0];
        self.wic[1] = 2.0 * v2 - self.wic[1];
        // The peak at 2.2 sqrt(Q): about +10 dB at Q 2, +17 dB at Q 10.
        let y = (v1 * 2.2 / self.wq.sqrt() + 0.5 * self.wlow * v2) * self.level.next();
        // The buffer transistor runs out above full scale (and six wahs
        // in a row at the top of their range stay finite).
        if y.abs() <= 1.0 {
            y
        } else {
            y.signum() * (1.0 + (y.abs() - 1.0).tanh())
        }
    }

    fn freeze(&mut self, x: f32) -> f32 {
        let n = ((FREEZE_SECONDS * self.sr) as usize + 4).min(self.buf.len());
        let fast = self.env.tick(x);
        let slow = self.env2.tick(x);
        if !self.held {
            self.buf[self.wpos] = x;
            let w = self.wpos + 1;
            self.wpos = if w >= n { w - n } else { w };
        }
        // A strong new note (re)captures once enough of it is in.
        if fast > self.sense && fast > slow * 1.8 {
            self.quiet = (0.12 * self.sr) as u32;
            self.held = false;
            self.fade = 0.0;
        }
        if self.quiet > 0 {
            self.quiet -= 1;
            if self.quiet == 0 {
                self.held = true;
                self.grain = n - 4;
                self.reads = [0.0, 0.5];
                self.hold_gain = 0.0;
            }
        }
        let mut frozen = 0.0;
        if self.held {
            // Two overlapping windowed readers over the captured grain.
            let g = self.grain as f32;
            for r in &mut self.reads {
                let pos = *r * g;
                let i = pos as usize;
                let fr = pos - i as f32;
                // Every index below 2n: one subtraction wraps it, the
                // same as `%`.
                let wrap = |k: usize| if k >= n { k - n } else { k };
                let base = wrap(self.wpos + n - self.grain);
                let a = self.buf[wrap(base + i)];
                let b = self.buf[wrap(base + i + 1)];
                let win = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * *r).cos();
                frozen += (a + (b - a) * fr) * win;
                *r += 1.0 / g;
                if *r >= 1.0 {
                    *r -= 1.0;
                }
            }
            self.hold_gain = (self.hold_gain + self.hold_rise).min(1.0);
            self.fade = (self.fade + 1.0 / (0.03 * self.sr)).min(1.0);
        }
        frozen * self.hold_gain * self.fade * self.level.next() + x * self.dry
    }
}

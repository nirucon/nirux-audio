#![allow(clippy::needless_range_loop)]
//! The time pedals: the four delays and the four reverbs, usable in any
//! slot. They run at the host rate (a delay or a reverb has nothing to
//! alias); a slot before the amp hands them its oversampled signal through
//! a down- and up-sampler on the wet path only, so the dry path stays at
//! the oversampled rate, untouched.
//!
//! A slot holds every engine it can be (a ten second delay line, the
//! spring, a reverb), all made when the rig is made: nothing is allocated
//! while it plays. A slot before the amp is mono, a loop slot has two
//! channels (DUAL plays amp A left and amp B right through it).
//!
//! Bypass keeps the trails: the input fades out and the echoes ring on.
use crate::delays::{mix_gains, Delay, Settings, Voice};
use crate::params::{self, Kind};
use niruaudio::dsp::oversample::Oversampler;
use niruaudio::dsp::{time_coef, Biquad, Shape};
use niruaudio::engines::verb;

/// Inner block (the engine's chunk).
const CH: usize = crate::engine::CH;

/// Whether a pedal kind is one of the time pedals.
pub fn is_time(k: Kind) -> bool {
    matches!(
        k,
        Kind::TapeDelay
            | Kind::DigitalDelay
            | Kind::AmbientDelay
            | Kind::ModernDelay
            | Kind::Spring
            | Kind::DarkPlate
            | Kind::Cloud
            | Kind::ReverseVerb
            | Kind::IrVerb
    )
}

/// FERRIC's FEEDBACK (0..1) as a loop gain: up to 0.97 at 90 %, then on
/// to 1.15 at the top, where the tape runs away into its saturation (the
/// record head bounds it, under -3 dBFS).
pub fn tape_feedback(k: f32) -> f32 {
    let k = k.clamp(0.0, 1.0);
    if k < 0.9 {
        0.97 * k / 0.9
    } else {
        0.97 + (k - 0.9) / 0.1 * 0.18
    }
}

/// How long a time pedal rings after its input stops (seconds), for the
/// host's tail: `knobs` 0..100.
pub fn tail_secs(kind: Kind, knobs: [f32; 4]) -> f32 {
    tail_secs_at(kind, knobs, None)
}

/// `tail_secs` with a delay's time in ms when it is synced to the tempo.
pub fn tail_secs_at(kind: Kind, knobs: [f32; 4], synced_ms: Option<f32>) -> f32 {
    let time = synced_ms.unwrap_or_else(|| params::pedal_delay_ms(knobs[0]));
    let fb = (knobs[1] / 100.0).clamp(0.0, 1.0);
    let echoes = |ms: f32, g: f32| {
        if g >= 0.999 {
            return 60.0;
        }
        let repeats = if g > 0.01 {
            (-60.0 / (20.0 * g.log10())).min(200.0)
        } else {
            1.0
        };
        (ms / 1000.0 * (repeats + 1.0)).min(60.0)
    };
    match kind {
        Kind::TapeDelay => echoes(time, tape_feedback(fb)),
        Kind::DigitalDelay | Kind::AmbientDelay | Kind::ModernDelay => echoes(time, fb),
        Kind::Spring => params::spring_rt(knobs[0]) * 1.2,
        Kind::DarkPlate => params::plate_ms(knobs[0]) / 1000.0 * 1.5 + 0.3,
        Kind::Cloud => params::cloud_ms(knobs[0]) / 1000.0 * 1.5 + 1.5,
        Kind::ReverseVerb => 2.0 * params::reverse_ms(knobs[0]) / 1000.0 + 8.0,
        _ => 0.0,
    }
}

// ---- The spring ----------------------------------------------------------------

/// Stages of the dispersive allpass chain in each spring.
const STAGES: usize = 14;
/// The three springs of a tank (ms); the right channel's are longer.
const SPRING_MS: [f32; 3] = [37.3, 41.9, 47.7];

/// A stretched first-order allpass chain: (a + z^-K) / (1 + a z^-K) per
/// stage, which spreads a click into the spring's falling chirp.
struct Chirp {
    x: [[f32; 8]; STAGES],
    y: [[f32; 8]; STAGES],
    pos: usize,
    k: usize,
}

impl Chirp {
    fn new(k: usize) -> Chirp {
        Chirp {
            x: [[0.0; 8]; STAGES],
            y: [[0.0; 8]; STAGES],
            pos: 0,
            k: k.clamp(1, 7),
        }
    }
    #[inline]
    fn tick(&mut self, mut v: f32, a: f32, stages: usize) -> f32 {
        let p = self.pos;
        let q = (p + 8 - self.k) & 7;
        for s in 0..stages {
            let out = a * v + self.x[s][q] - a * self.y[s][q];
            self.x[s][p] = v;
            self.y[s][p] = out;
            v = out;
        }
        self.pos = (p + 1) & 7;
        v
    }
    fn clear(&mut self) {
        self.x = [[0.0; 8]; STAGES];
        self.y = [[0.0; 8]; STAGES];
    }
}

struct Coil {
    buf: Box<[f32]>,
    mask: usize,
    len: usize,
    w: usize,
    chirp: Chirp,
    lp: Biquad,
    hp: Biquad,
}

/// COIL: a three spring tank per channel. Each spring is a delay line
/// with the dispersive chain and the tank's band limits in its loop, so
/// every round trip chirps and darkens further (the drip and the boing).
pub struct Spring {
    sr: f32,
    coils: Vec<[Coil; 3]>,
    pre: [Biquad; 2],
    g: f32,
    a: f32,
    stages: usize,
    key: Option<[i32; 3]>,
}

impl Spring {
    pub fn new(sr: f32, chans: usize) -> Spring {
        let k = ((2.0 * sr / 48000.0).round() as usize).clamp(1, 7);
        let coils = (0..chans.clamp(1, 2))
            .map(|c| {
                std::array::from_fn(|i| {
                    let ms = SPRING_MS[i] * if c == 0 { 1.0 } else { 1.05 };
                    let len = (ms * 0.001 * sr) as usize;
                    let size = (len + 4).next_power_of_two();
                    Coil {
                        buf: niruaudio::dsp::touched_zeros(size),
                        mask: size - 1,
                        len,
                        w: 0,
                        chirp: Chirp::new(k),
                        lp: Biquad::default(),
                        hp: Biquad::default(),
                    }
                })
            })
            .collect();
        Spring {
            sr,
            coils,
            pre: [Biquad::default(); 2],
            g: 0.0,
            a: 0.6,
            stages: STAGES,
            key: None,
        }
    }

    pub fn reset(&mut self) {
        for side in &mut self.coils {
            for c in side.iter_mut() {
                c.buf.fill(0.0);
                c.w = 0;
                c.chirp.clear();
                c.lp.reset();
                c.hp.reset();
            }
        }
        for b in &mut self.pre {
            b.reset();
        }
    }

    /// DWELL (RT60 seconds), TONE and DRIP, each 0..1 but dwell in s.
    pub fn set(&mut self, rt: f32, tone: f32, drip: f32) {
        let key = [
            (rt * 100.0).round() as i32,
            (tone * 200.0).round() as i32,
            (drip * 200.0).round() as i32,
        ];
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        let sr = self.sr;
        let mean = SPRING_MS.iter().sum::<f32>() / 3.0 * 0.001;
        self.g = 10f32.powf(-3.0 * mean / rt.max(0.1)).min(0.97);
        self.a = 0.45 + 0.3 * drip;
        self.stages = 8 + (6.0 * drip).round() as usize;
        let lp = 2400.0 + 3600.0 * tone;
        for side in &mut self.coils {
            for c in side.iter_mut() {
                c.lp.design(Shape::LowPass, sr, lp.min(0.45 * sr), 0.7, 0.0);
                c.hp.design(Shape::HighPass, sr, 140.0, 0.6, 0.0);
            }
        }
        for b in &mut self.pre {
            // Drip: the transients hit the springs harder.
            b.design(Shape::HighShelf, sr, 1800.0, 0.7, 9.0 * drip);
        }
    }

    /// Wet only, in place.
    pub fn process(&mut self, x: &mut [f32], side: usize) {
        let side = side.min(self.coils.len() - 1);
        let (g, a, stages) = (self.g, self.a, self.stages);
        let pre = &mut self.pre[side];
        let coils = &mut self.coils[side];
        for v in x.iter_mut() {
            let inp = pre.tick(*v) * 0.6;
            let mut out = 0.0;
            for c in coils.iter_mut() {
                let rd = c.buf[(c.w + c.mask + 1 - c.len) & c.mask];
                let y = c.chirp.tick(rd, a, stages);
                let y = c.hp.tick(c.lp.tick(y));
                out += y;
                c.write(inp + g * y);
            }
            *v = out * 0.7;
        }
    }
}

impl Coil {
    #[inline]
    fn write(&mut self, v: f32) {
        self.buf[self.w] = v;
        self.w = (self.w + 1) & self.mask;
    }
}

// ---- A slot -----------------------------------------------------------------------

/// A slot's time pedal and everything it may be.
pub struct TimeSlot {
    sr: f32,
    chans: usize,
    kind: Kind,
    on: bool,
    knobs: [f32; 4],
    started: bool,
    delay: Delay,
    set: Settings,
    spring: Spring,
    verb: Box<verb::reverb::Reverb>,
    verb_vals: Vec<f32>,
    /// GROTTO's IR (1.3; its tail is `engine.rs`'s to report).
    pub ir: crate::irverb::IrVerb,
    /// What enters the effect (bypass fades it out: trails).
    inp: f32,
    inp_k: f32,
    dry: f32,
    wet: f32,
    dry_t: f32,
    wet_t: f32,
    /// Samples since the wet output was last heard.
    quiet: usize,
    // Before the amp: the wet path's rate converters.
    down: Oversampler,
    up: Oversampler,
}

impl TimeSlot {
    pub fn new(sr: f32, chans: usize) -> TimeSlot {
        TimeSlot {
            sr,
            chans: chans.clamp(1, 2),
            kind: Kind::Empty,
            on: false,
            knobs: [-1.0; 4],
            started: false,
            delay: Delay::new(sr, chans),
            set: Settings::default(),
            spring: Spring::new(sr, chans),
            verb: Box::new(verb::reverb::Reverb::new(sr)),
            verb_vals: verb::params::defaults(),
            ir: crate::irverb::IrVerb::new(sr, chans),
            inp: 0.0,
            inp_k: time_coef(sr, 10.0),
            dry: 1.0,
            wet: 0.0,
            dry_t: 1.0,
            wet_t: 0.0,
            quiet: usize::MAX,
            down: Oversampler::new(),
            up: Oversampler::new(),
        }
    }

    /// Bytes held by the slot's buffers.
    pub fn memory(&self) -> usize {
        self.delay.memory()
    }

    pub fn reset(&mut self) {
        self.delay.reset();
        self.spring.reset();
        self.verb.reset();
        self.ir.reset();
        self.down.reset();
        self.up.reset();
        self.quiet = usize::MAX;
    }

    /// Whether `process` has anything to do: a time pedal that is on or
    /// still ringing.
    pub fn active(&self) -> bool {
        is_time(self.kind) && (self.on || self.inp > 1e-6 || self.quiet < self.sr as usize * 2)
    }

    /// Read the slot's settings (once per block). Not a time pedal: the
    /// slot goes quiet at once.
    pub fn prepare(&mut self, kind: Kind, on: bool, k: [f32; 4]) {
        let kind = if is_time(kind) { kind } else { Kind::Empty };
        let first = !self.started;
        self.started = true;
        // GROTTO without an IR passes the dry signal (as if bypassed).
        self.on = on && kind != Kind::Empty && (kind != Kind::IrVerb || self.ir.has_ir());
        if kind != self.kind {
            self.kind = kind;
            self.knobs = [-1.0; 4];
            self.delay.reset();
            self.spring.reset();
            self.verb.reset();
            self.ir.reset();
            self.quiet = usize::MAX;
            self.inp = 0.0;
        }
        if first && self.on {
            self.inp = 1.0;
        }
        if k == self.knobs || kind == Kind::Empty {
            return;
        }
        self.knobs = k;
        let [_, b, c, d] = k.map(|v| (v / 100.0).clamp(0.0, 1.0));
        let (dg, wg) = mix_gains(c);
        // Each pedal's wet about 3 dB under the dry at noon (the reverb
        // engine's wet is scaled for a send, quieter than a pedal's).
        let makeup = match kind {
            Kind::Spring => 0.63,
            // The IR is normalised when it is built (`irverb.rs`).
            Kind::IrVerb => 1.0,
            Kind::DarkPlate => 2.8,
            Kind::Cloud => 2.5,
            Kind::ReverseVerb => 4.2,
            _ => 1.0,
        };
        self.dry_t = dg;
        self.wet_t = wg * makeup;
        if first {
            self.dry = dg;
            self.wet = wg;
        }
        use verb::params as p;
        let v = &mut self.verb_vals;
        let delay = |voice, feedback: f32| Settings {
            voice,
            ms: params::pedal_delay_ms(k[0]),
            feedback,
            character: d,
            stereo: 1,
        };
        match kind {
            Kind::TapeDelay => self.set = delay(Voice::Tape, tape_feedback(b)),
            Kind::DigitalDelay => self.set = delay(Voice::Digital, b),
            Kind::AmbientDelay => self.set = delay(Voice::Ambient, b),
            Kind::ModernDelay => self.set = delay(Voice::Modern, b),
            Kind::Spring => self.spring.set(params::spring_rt(k[0]), b, d),
            Kind::IrVerb => self.ir.set(b, crate::irverb::pre_ms(k[3]), first),
            Kind::DarkPlate => {
                v[p::SPACE] = 2.0; // Plate
                v[p::DECAY] = params::plate_ms(k[0]);
                v[p::SIZE] = 55.0;
                v[p::PREDELAY] = params::plate_pre_ms(k[3]);
                v[p::LOW_DECAY] = 115.0;
                v[p::HIGH_DECAY] = 70.0 - 58.0 * b;
                v[p::EARLY] = 25.0;
                v[p::MODULATION] = 25.0;
                v[p::LOW_CUT] = 70.0;
                v[p::HIGH_CUT] = 10000.0 * 0.16f32.powf(b);
                v[p::SWELL] = 0.0;
            }
            Kind::Cloud => {
                v[p::SPACE] = 6.0; // Abyss
                v[p::DECAY] = params::cloud_ms(k[0]);
                v[p::SIZE] = 100.0;
                v[p::PREDELAY] = 40.0;
                v[p::LOW_DECAY] = 100.0;
                v[p::HIGH_DECAY] = 35.0 + 50.0 * b;
                v[p::EARLY] = 0.0;
                v[p::MODULATION] = 40.0 + 60.0 * d;
                v[p::LOW_CUT] = 90.0;
                v[p::HIGH_CUT] = 2500.0 * 6f32.powf(b);
                v[p::SWELL] = 1200.0 * d;
            }
            Kind::ReverseVerb => {
                v[p::SPACE] = 3.0; // Hall
                v[p::DECAY] = 800.0 + 7200.0 * d;
                v[p::SIZE] = 30.0 + 70.0 * d;
                v[p::PREDELAY] = 0.0;
                v[p::LOW_DECAY] = 100.0;
                v[p::HIGH_DECAY] = 60.0;
                v[p::EARLY] = 0.0;
                v[p::MODULATION] = 50.0;
                v[p::LOW_CUT] = 80.0;
                v[p::HIGH_CUT] = 12000.0;
                v[p::SWELL] = 0.0;
                self.set = Settings {
                    voice: Voice::Reverse,
                    ms: params::reverse_ms(k[0]),
                    feedback: 0.0,
                    character: b,
                    stereo: 1,
                };
            }
            _ => {}
        }
        v[p::MIX] = 100.0;
        v[p::OUTPUT] = 0.0;
        v[p::PITCH] = 0.0;
        v[p::FREEZE] = 0.0;
        v[p::DUCKING] = 0.0;
        v[p::DRIVE] = 0.0;
        v[p::WIDTH] = 100.0;
    }

    /// A delay pedal's time (once per block, after `prepare`): `Some(ms)`
    /// when the slot is synced to the tempo, None for the TIME knob.
    pub fn set_sync_ms(&mut self, ms: Option<f32>) {
        if matches!(
            self.kind,
            Kind::TapeDelay | Kind::DigitalDelay | Kind::AmbientDelay | Kind::ModernDelay
        ) {
            self.set.ms = match ms {
                Some(ms) => ms.clamp(1.0, crate::delays::MAX_MS),
                None => params::pedal_delay_ms(self.knobs[0]),
            };
        }
    }

    /// The wet signal of `l` (and `r`), in place, at the host rate.
    fn wet(&mut self, l: &mut [f32], r: Option<&mut [f32]>, in_gain: f32) {
        match self.kind {
            Kind::TapeDelay | Kind::DigitalDelay | Kind::AmbientDelay | Kind::ModernDelay => {
                self.delay.process(&self.set, in_gain, l, r);
            }
            Kind::IrVerb => self.ir.wet(l, r),
            Kind::Spring => {
                for v in l.iter_mut() {
                    *v *= in_gain;
                }
                self.spring.process(l, 0);
                if let Some(r) = r {
                    for v in r.iter_mut() {
                        *v *= in_gain;
                    }
                    self.spring.process(r, 1);
                }
            }
            Kind::DarkPlate | Kind::Cloud | Kind::ReverseVerb => {
                let n = l.len();
                let mut a = [0.0f32; CH];
                let mut b = [0.0f32; CH];
                let two = r.is_some();
                for k in 0..n {
                    a[k] = l[k] * in_gain;
                }
                match &r {
                    Some(r) => {
                        for k in 0..n {
                            b[k] = r[k] * in_gain;
                        }
                    }
                    None => b[..n].copy_from_slice(&a[..n]),
                }
                self.verb
                    .process(&self.verb_vals, None, &mut a[..n], &mut b[..n]);
                if self.kind == Kind::ReverseVerb {
                    if two {
                        self.delay
                            .process(&self.set, 1.0, &mut a[..n], Some(&mut b[..n]));
                    } else {
                        for k in 0..n {
                            a[k] = 0.5 * (a[k] + b[k]);
                        }
                        self.delay.process(&self.set, 1.0, &mut a[..n], None);
                    }
                }
                match r {
                    Some(r) => {
                        l[..n].copy_from_slice(&a[..n]);
                        r[..n].copy_from_slice(&b[..n]);
                    }
                    None if self.kind == Kind::ReverseVerb => l[..n].copy_from_slice(&a[..n]),
                    None => {
                        for k in 0..n {
                            l[k] = 0.5 * (a[k] + b[k]);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The block's input gain ramp, per sample (fades in or out).
    fn next_inp(&mut self) -> f32 {
        let t = if self.on { 1.0 } else { 0.0 };
        self.inp += self.inp_k * (t - self.inp);
        if (self.inp - t).abs() < 1e-6 {
            self.inp = t;
        }
        self.inp
    }

    /// At the host rate, in place: `a` (and `b`, the right side in DUAL).
    /// `a.len() <= CH`.
    pub fn process(&mut self, a: &mut [f32], b: Option<&mut [f32]>) {
        let n = a.len().min(CH);
        let mut wa = [0.0f32; CH];
        let mut wb = [0.0f32; CH];
        // The input ramp: applied to a copy so dry stays untouched.
        let mut g = [0.0f32; CH];
        for k in 0..n {
            g[k] = self.next_inp();
        }
        for k in 0..n {
            wa[k] = a[k] * g[k];
        }
        let two = b.is_some() && self.chans == 2;
        if let Some(b) = &b {
            for k in 0..n {
                wb[k] = b[k] * g[k];
            }
        }
        if two {
            self.wet(&mut wa[..n], Some(&mut wb[..n]), 1.0);
        } else {
            self.wet(&mut wa[..n], None, 1.0);
        }
        let mut peak = 0.0f32;
        let k_mix = self.inp_k;
        for k in 0..n {
            self.dry += k_mix * (self.dry_t - self.dry);
            self.wet += k_mix * (self.wet_t - self.wet);
            // Bypassed: the dry is the whole signal again.
            let on = g[k];
            let dg = 1.0 + on * (self.dry - 1.0);
            a[k] = a[k] * dg + wa[k] * self.wet;
            peak = peak.max(wa[k].abs());
        }
        if let Some(b) = b {
            for k in 0..n {
                let on = g[k];
                let dg = 1.0 + on * (self.dry - 1.0);
                let w = if two { wb[k] } else { wa[k] };
                b[k] = b[k] * dg + w * self.wet;
                peak = peak.max(w.abs());
            }
        }
        self.track(peak, n);
    }

    fn track(&mut self, peak: f32, n: usize) {
        if peak > 1e-5 || self.on {
            self.quiet = 0;
        } else {
            self.quiet = self.quiet.saturating_add(n);
        }
    }

    /// Before the amp: `x` holds `factor` samples per host sample.
    pub fn process_os(&mut self, x: &mut [f32], factor: usize) {
        self.down.set_factor(factor);
        self.up.set_factor(factor);
        let f = self.down.factor();
        let n = (x.len() / f).min(CH);
        let mut h = [0.0f32; CH];
        self.down.down_block(&x[..n * f], &mut h[..n]);
        let mut g = [0.0f32; CH];
        for k in 0..n {
            g[k] = self.next_inp();
            h[k] *= g[k];
        }
        self.wet(&mut h[..n], None, 1.0);
        let peak = h[..n].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let mut u = [0.0f32; CH * 4];
        self.up.up_block(&h[..n], &mut u[..n * f]);
        for k in 0..n {
            self.dry += self.inp_k * (self.dry_t - self.dry);
            self.wet += self.inp_k * (self.wet_t - self.wet);
            let dg = 1.0 + g[k] * (self.dry - 1.0);
            for j in 0..f {
                let i = k * f + j;
                x[i] = x[i] * dg + u[i] * self.wet;
            }
        }
        self.track(peak, n);
    }
}

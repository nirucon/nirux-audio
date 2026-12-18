//! One sounding note of the piano, electric piano and tape engines.
//!
//! Pianos and EPs are modal: every partial is a decaying sine made by a
//! complex rotation (four multiplies a sample), eight in a lane so the
//! compiler vectorises them. Tape (Mellotron-style) voices are synthesized
//! from band-limited saws, formant filters and breath noise.
use super::dsp::*;
use super::params::*;
use super::piano::{self, Pool, SVoice, Set};

pub const LANES: usize = 16;

/// Level of each instrument, so they sit about equally loud.
const ENGINE_GAIN: [f32; 9] = [1.35, 1.5, 1.27, 1.55, 0.8, 0.5, 0.63, 0.63, 1.35];
/// Level of the sampled grand (matched to the modelled grand on the
/// level test's phrase).
pub const SAMPLED_GAIN: f32 = 0.68;

/// What a sampled voice needs while it renders.
#[derive(Clone, Copy)]
pub struct SmpCtx<'a> {
    pub set: Option<&'static Set>,
    pub pool: Option<&'a Pool>,
    pub slot: usize,
    /// Rendering offline: wait for the disk instead of fading.
    pub offline: bool,
}

impl SmpCtx<'_> {
    pub const NONE: SmpCtx<'static> = SmpCtx {
        set: None,
        pool: None,
        slot: 0,
        offline: false,
    };
}
pub const OSCS: usize = LANES * 8;
/// Samples `Bank::render` runs a lane through at a time.
const BANK_RUN: usize = 32;

/// Everything a note needs to know when it starts.
#[derive(Clone, Copy, Debug)]
pub struct NoteSetup {
    pub sr: f32,
    pub a4: f32,
    pub stretch: f32,
    pub hammer: f32,
    pub felt: f32,
    pub unison: f32,
    pub decay: f32,
    pub soft: f32,
    pub bark: f32,
    pub bell: f32,
    pub wow: f32,
    pub release_noise: f32,
    pub pitch: f32,
    pub seed: u32,
}

#[derive(Clone, Copy)]
#[repr(C, align(32))]
struct Lane {
    re: [f32; 8],
    im: [f32; 8],
    cr: [f32; 8],
    ci: [f32; 8],
}

const ZERO_LANE: Lane = Lane {
    re: [0.0; 8],
    im: [0.0; 8],
    cr: [0.0; 8],
    ci: [0.0; 8],
};

/// A bank of decaying sines.
pub struct Bank {
    lanes: [Lane; LANES],
    /// Angle per sample at the note's own pitch.
    w0: [f32; OSCS],
    /// The natural 60 dB decay time of each partial.
    t60: [f32; OSCS],
    /// The decay time in use (natural or damped).
    t60_now: [f32; OSCS],
    count: usize,
    used: usize,
}

impl Bank {
    fn new() -> Self {
        Bank {
            lanes: [ZERO_LANE; LANES],
            w0: [0.0; OSCS],
            t60: [1.0; OSCS],
            t60_now: [1.0; OSCS],
            count: 0,
            used: 0,
        }
    }

    fn clear(&mut self) {
        self.count = 0;
        self.used = 0;
    }

    /// Add a partial (silently ignored when full). Starts at sine phase 0.
    fn add(&mut self, w: f32, amp: f32, t60: f32) {
        self.add_at(w, amp, t60, 0.0);
    }

    /// Add a partial starting at `phase` (radians).
    fn add_at(&mut self, w: f32, amp: f32, t60: f32, phase: f32) {
        if self.count >= OSCS || !(w > 0.0 && w < 3.1) || amp.abs() < 1e-7 {
            return;
        }
        let i = self.count;
        let (l, j) = (i / 8, i % 8);
        let (ps, pc) = phase.sin_cos();
        self.lanes[l].re[j] = amp * pc;
        self.lanes[l].im[j] = amp * ps;
        self.w0[i] = w;
        self.t60[i] = t60;
        self.t60_now[i] = t60;
        self.count += 1;
        self.used = self.count.div_ceil(8);
        // Unused slots of the last lane stay silent.
        for k in self.count..self.used * 8 {
            let (l, j) = (k / 8, k % 8);
            self.lanes[l].re[j] = 0.0;
            self.lanes[l].im[j] = 0.0;
            self.lanes[l].cr[j] = 1.0;
            self.lanes[l].ci[j] = 0.0;
        }
    }

    /// Set the rotation of every partial for a pitch factor and the
    /// decay times in `t60_now`.
    fn tune(&mut self, sr: f32, factor: f32) {
        for i in 0..self.count {
            let g = t60_gain(sr, self.t60_now[i]);
            let w = (self.w0[i] * factor).min(3.1);
            let (s, c) = w.sin_cos();
            let (l, j) = (i / 8, i % 8);
            self.lanes[l].cr[j] = g * c;
            self.lanes[l].ci[j] = g * s;
        }
    }

    /// Damp every partial toward `t60(w)` (a damper falling), keeping
    /// those that already decay faster.
    fn damp(&mut self, sr: f32, factor: f32, damp: impl Fn(f32) -> f32) {
        for i in 0..self.count {
            let d = damp(self.w0[i] * sr / TAU);
            self.t60_now[i] = self.t60[i].min(d);
        }
        self.tune(sr, factor);
    }

    fn undamp(&mut self, sr: f32, factor: f32) {
        self.t60_now[..self.count].copy_from_slice(&self.t60[..self.count]);
        self.tune(sr, factor);
    }

    /// One sample (what `render` makes per sample; kept for its test).
    #[cfg(test)]
    fn tick(&mut self) -> f32 {
        let mut acc = [0.0f32; 8];
        for lane in self.lanes[..self.used].iter_mut() {
            for j in 0..8 {
                let r = lane.re[j] * lane.cr[j] - lane.im[j] * lane.ci[j];
                let i = lane.re[j] * lane.ci[j] + lane.im[j] * lane.cr[j];
                lane.re[j] = r;
                lane.im[j] = i;
                acc[j] += i;
            }
        }
        acc.iter().sum()
    }

    /// `tick` for every sample of `out`, a lane at a time: each lane's
    /// state stays in registers through the run instead of a load and a
    /// store per sample. Every sum is made in the same order as `tick`'s
    /// (lanes in turn into each slot, then the slots), so the samples are
    /// the same to the bit.
    fn render(&mut self, out: &mut [f32]) {
        for chunk in out.chunks_mut(BANK_RUN) {
            let m = chunk.len();
            let mut acc = [[0.0f32; 8]; BANK_RUN];
            for lane in self.lanes[..self.used].iter_mut() {
                let (mut re, mut im) = (lane.re, lane.im);
                let (cr, ci) = (lane.cr, lane.ci);
                for a in acc[..m].iter_mut() {
                    for j in 0..8 {
                        let r = re[j] * cr[j] - im[j] * ci[j];
                        let i = re[j] * ci[j] + im[j] * cr[j];
                        re[j] = r;
                        im[j] = i;
                        a[j] += i;
                    }
                }
                lane.re = re;
                lane.im = im;
            }
            for (o, a) in chunk.iter_mut().zip(acc.iter()) {
                *o = a.iter().sum();
            }
        }
    }

    /// The amplitude of the loudest partial, squared.
    fn energy(&self) -> f32 {
        let mut m = 0.0f32;
        for lane in self.lanes[..self.used].iter() {
            for j in 0..8 {
                m = m.max(lane.re[j] * lane.re[j] + lane.im[j] * lane.im[j]);
            }
        }
        m
    }
}

/// Inharmonicity coefficient of a piano string.
pub fn inharmonicity(key: f32, upright: bool) -> f32 {
    let k = key.clamp(0.0, 127.0);
    let lg = if k < 40.0 {
        -3.9 + (40.0 - k) * 0.012
    } else {
        -3.9 + (k - 40.0) / 48.0 * 2.2
    };
    let b = 10f32.powf(lg);
    if upright {
        b * 2.2
    } else {
        b
    }
}

/// Stretch tuning in cents for a key (Railsback-like).
pub fn stretch_cents(key: f32, amount: f32) -> f32 {
    let d = (key - 69.0) / 12.0;
    amount * 2.6 * d * d.abs()
}

/// The top keys of a piano have no dampers.
pub const UNDAMPED_FROM: u8 = 89;

pub struct Voice {
    pub active: bool,
    pub key: u8,
    pub engine: usize,
    /// The key is down.
    pub held: bool,
    /// Held by the sostenuto pedal.
    pub sost: bool,
    /// The damper is down (released, no pedal).
    pub damped: bool,
    pub order: u64,
    pub vel: f32,
    pub age: u32,
    /// Fading out (stolen or switched away).
    pub fading: bool,
    fade: f32,
    fade_step: f32,
    gain: f32,
    pan: (f32, f32),
    sr: f32,
    pitch: f32,
    bank: Bank,
    rng: Rng,
    // Noises.
    thump: f32,
    thump_k: f32,
    thump_amp: f32,
    thump_lp: Svf,
    rel: f32,
    rel_k: f32,
    rel_amp: f32,
    rel_lp: Lp1,
    // EP pickup.
    contact: f32,
    contact_step: f32,
    drive: f32,
    offset: f32,
    form: Svf,
    // Tape voices.
    base_hz: f32,
    saws: [Saw; 3],
    detune: [f32; 3],
    phase: f32,
    vib: f32,
    wob: [f32; 2],
    wob_rate: [f32; 2],
    wob_depth: f32,
    cents: f32,
    env: f32,
    env_target: f32,
    env_k_on: f32,
    env_k_off: f32,
    formants: [Svf; 4],
    form_gain: [f32; 4],
    breath: Svf,
    lp: Lp1,
    dt: [f32; 3],
    pub tape_s: f32,
    /// Grand (sampled) with the samples loaded.
    pub smp: SVoice,
}

#[inline]
fn fast_sin(phase: f32) -> f32 {
    // phase in 0..1, a 5th order odd polynomial on -pi/2..pi/2 folded.
    let mut x = phase - phase.floor();
    x = if x < 0.25 {
        x
    } else if x < 0.75 {
        0.5 - x
    } else {
        x - 1.0
    };
    let x = x * TAU;
    let x2 = x * x;
    x * (1.0 - x2 * (1.0 / 6.0 - x2 * (1.0 / 120.0 - x2 / 5040.0)))
}

impl Voice {
    pub fn new(sr: f32) -> Self {
        Voice {
            active: false,
            key: 0,
            engine: 0,
            held: false,
            sost: false,
            damped: false,
            order: 0,
            vel: 0.0,
            age: 0,
            fading: false,
            fade: 1.0,
            fade_step: 0.0,
            gain: 1.0,
            pan: (0.707, 0.707),
            sr,
            pitch: 1.0,
            bank: Bank::new(),
            rng: Rng::new(1),
            thump: 0.0,
            thump_k: 0.0,
            thump_amp: 0.0,
            thump_lp: Svf::default(),
            rel: 0.0,
            rel_k: 0.0,
            rel_amp: 0.0,
            rel_lp: Lp1::default(),
            contact: 1.0,
            contact_step: 0.0,
            drive: 1.0,
            offset: 0.0,
            form: Svf::default(),
            base_hz: 440.0,
            saws: [Saw::default(); 3],
            detune: [1.0; 3],
            phase: 0.0,
            vib: 0.0,
            wob: [0.0; 2],
            wob_rate: [0.0; 2],
            wob_depth: 0.0,
            cents: 0.0,
            env: 0.0,
            env_target: 0.0,
            env_k_on: 0.0,
            env_k_off: 0.0,
            formants: [Svf::default(); 4],
            form_gain: [0.0; 4],
            breath: Svf::default(),
            lp: Lp1::default(),
            dt: [0.0; 3],
            tape_s: 0.0,
            smp: SVoice::default(),
        }
    }

    pub fn is_piano(&self) -> bool {
        self.engine == GRAND || self.engine == UPRIGHT || self.engine == SAMPLED
    }

    /// Playing samples (Grand (sampled) with the pack loaded).
    pub fn is_sampled(&self) -> bool {
        self.engine == SAMPLED && self.smp.on
    }

    pub fn is_tape(&self) -> bool {
        (CHOIR..=FLUTE).contains(&self.engine)
    }

    /// Start a note. `vel` is the curved velocity 0..1, `level` the gain.
    /// Grand (sampled) plays its samples when `ctx` has them, else the
    /// modelled grand.
    pub fn start(
        &mut self,
        engine: usize,
        key: u8,
        vel: f32,
        level: f32,
        s: &NoteSetup,
        ctx: &SmpCtx,
    ) {
        self.active = true;
        self.key = key;
        self.engine = engine;
        self.held = true;
        self.sost = false;
        self.damped = false;
        self.vel = vel;
        self.age = 0;
        self.fading = false;
        self.fade = 1.0;
        self.fade_step = 0.0;
        self.gain = level * ENGINE_GAIN[engine.min(ENGINE_GAIN.len() - 1)];
        self.sr = s.sr;
        self.pitch = s.pitch;
        self.rng = Rng::new(s.seed ^ (key as u32).wrapping_mul(7919));
        self.bank.clear();
        self.thump = 0.0;
        self.rel = 0.0;
        self.tape_s = 0.0;
        let p = (key as f32 - 64.0) / 44.0;
        let p = p.clamp(-1.0, 1.0);
        self.pan = (((1.0 - p) * 0.5).sqrt(), ((1.0 + p) * 0.5).sqrt());
        if let (Some(pool), true) = (ctx.pool, self.smp.is_streaming()) {
            // The slot's previous note was still streaming.
            self.smp.stop(pool, ctx.slot);
        }
        self.smp.on = false;
        match engine {
            SAMPLED => {
                let started = match (ctx.set, ctx.pool) {
                    (Some(set), Some(pool)) => self.smp.start(
                        set,
                        pool,
                        ctx.slot,
                        &piano::Start {
                            sr: s.sr,
                            key,
                            vel,
                            // The recording has its own stretch (50 %);
                            // Stretch takes it out or adds more.
                            cents: stretch_cents(key as f32, s.stretch - 0.5),
                            a4: s.a4,
                            pitch: s.pitch,
                            hammer: s.hammer,
                            felt: s.felt,
                            soft: s.soft,
                            decay: s.decay,
                            release_noise: s.release_noise,
                        },
                    ),
                    _ => false,
                };
                if started {
                    self.gain = level * SAMPLED_GAIN;
                } else {
                    self.start_piano(false, s);
                }
            }
            GRAND | UPRIGHT => self.start_piano(engine == UPRIGHT, s),
            TINE | REED => self.start_ep(engine == REED, s),
            _ => self.start_tape(engine, s),
        }
    }

    fn start_piano(&mut self, upright: bool, s: &NoteSetup) {
        let sr = s.sr;
        let key = self.key as f32;
        let v = self.vel;
        let f0 = key_hz(key + stretch_cents(key, s.stretch) * 0.01, s.a4);
        let b = inharmonicity(key, upright);
        // Hammer hardness: velocity, the Hammer control, felt and soft pedal.
        let hh = (0.08 + 0.72 * v + 0.45 * (s.hammer - 0.5) - 0.55 * s.felt - 0.3 * s.soft)
            .clamp(0.0, 1.0);
        let fc = 350.0 * 22f32.powf(hh) * if upright { 1.15 } else { 1.0 };
        let decay = 2f32.powf((s.decay - 0.5) * 3.0);
        let t1 = (30.0 * 2f32.powf(-(key - 36.0) / 15.0)).clamp(0.8, 36.0)
            * decay
            * if upright { 0.55 } else { 1.0 };
        // Strings per note and the detune between them (cents).
        let strings = if key < 31.0 {
            1
        } else if key < 45.0 {
            2
        } else {
            3
        };
        let spread = s.unison * if upright { 3.2 } else { 1.6 } + 0.05;
        let mut det = [0.0f32; 3];
        for d in det.iter_mut().take(strings).skip(1) {
            *d = spread
                * (0.5 + 0.5 * self.rng.uni())
                * if self.rng.bi() > 0.0 { 1.0 } else { -1.0 };
        }
        let fmax = (sr * 0.45).min(17000.0);
        let x0 = 0.118;
        let prompt = (0.8 + 0.12 * (key - 21.0) / 87.0).clamp(0.75, 0.93);
        let mut amps = [0.0f32; 64];
        let mut freqs = [0.0f32; 64];
        let mut norm = 0.0;
        let mut np = 0;
        for n in 1..=64usize {
            let nf = n as f32;
            let fnn = f0 * nf * (1.0 + b * nf * nf).sqrt();
            if fnn > fmax {
                break;
            }
            let strike = (std::f32::consts::PI * nf * x0).sin().abs() + 0.05;
            let r = fnn / fc;
            let a = strike / (1.0 + r * r) / nf.powf(0.55);
            amps[n - 1] = a;
            freqs[n - 1] = fnn;
            norm += a * a;
            np = n;
        }
        let norm = 0.5 / norm.sqrt().max(1e-6);
        let per = OSCS / np.max(1);
        let comps = per.clamp(1, 2);
        for n in 0..np {
            let fnn = freqs[n];
            let a = amps[n] * norm;
            // The string's own dispersion spreads the partials' phases.
            let ph = if n == 0 { 0.0 } else { self.rng.uni() * TAU };
            let felt_cut = 1.0 + s.felt * 2.5 * fnn / 1000.0;
            let t = t1 / (1.0 + 2.6 * (fnn / 2200.0).powf(1.5)) / felt_cut;
            let w = TAU * fnn / sr;
            if comps == 1 {
                self.bank.add_at(w, a, t * 0.6, ph);
                continue;
            }
            // The prompt sound (fast) on the first string, the aftersound
            // (slow) on the detuned ones: beating and a two-stage decay.
            self.bank.add_at(w, a * prompt, t * 0.08, ph);
            let d = if strings > 1 {
                (det[1] + det[(strings - 1).min(2)]) * 0.5
            } else {
                0.0
            };
            let d = if n % 2 == 0 { d } else { -d * 0.8 };
            self.bank
                .add(w * (d / 1200.0).exp2(), a * (1.0 - prompt), t);
        }
        self.bank.tune(sr, self.pitch);
        // The hammer stays on the string for 1 to 4 ms (shorter when hard):
        // the sound grows in over that time.
        self.contact = 0.0;
        self.contact_step = 1.0 / ((0.0008 + 0.0032 * (1.0 - v)) * sr).max(1.0);
        // Hammer thump: a short burst of low noise.
        self.thump = 1.0;
        self.thump_k = t60_gain(sr, 0.04 + 0.04 * s.felt);
        self.thump_amp = 0.06 * v * v * (1.0 - 0.6 * s.felt) * (0.6 + 0.8 * s.hammer);
        self.thump_lp.set(sr, 180.0 + 1400.0 * hh, 0.8);
        self.thump_lp.reset();
        self.setup_release(s, 600.0);
    }

    fn setup_release(&mut self, s: &NoteSetup, hz: f32) {
        self.rel_k = t60_gain(s.sr, 0.09);
        self.rel_amp = 0.012 * s.release_noise * (0.4 + 0.6 * self.vel);
        self.rel_lp.set(s.sr, hz);
        self.rel_lp.z = 0.0;
    }

    fn start_ep(&mut self, reed: bool, s: &NoteSetup) {
        let sr = s.sr;
        let key = self.key as f32;
        let v = self.vel;
        let f0 = key_hz(key + stretch_cents(key, s.stretch) * 0.004, s.a4);
        let decay = 2f32.powf((s.decay - 0.5) * 2.5);
        let w = TAU * f0 / sr;
        if reed {
            let t1 = (3.6 * 2f32.powf(-(key - 36.0) / 24.0)).clamp(0.35, 6.0) * decay;
            self.bank.add(w, 1.0, t1);
            self.bank.add(w * 1.0006, 0.25, t1 * 0.3);
            self.bank
                .add(w * 6.27, 0.14 * s.bell * (0.4 + v), (t1 * 0.12).min(0.5));
            self.bank
                .add(w * 17.55, 0.04 * s.bell * v, (t1 * 0.03).min(0.08));
            self.drive = (0.18 + 0.62 * v.powf(1.2)) * (0.6 + 0.8 * s.bark);
            self.offset = 0.25 + 0.5 * s.bark;
            self.form.set(sr, 1050.0, 0.9);
            self.form.reset();
        } else {
            let t1 = (7.0 * 2f32.powf(-(key - 36.0) / 21.0)).clamp(0.6, 10.0) * decay;
            self.bank.add(w, 1.0, t1);
            // The tonebar, a hair off the tine: a slow shimmer.
            self.bank.add(w * 1.0009, 0.18, t1 * 1.3);
            self.bank
                .add(w * 6.27, 0.32 * s.bell * (0.25 + v), (t1 * 0.06).min(0.45));
            self.bank
                .add(w * 17.55, 0.09 * s.bell * v * v, (t1 * 0.012).min(0.07));
            self.drive = (0.25 + 1.5 * v.powf(1.4)) * (0.5 + 1.0 * s.bark);
            self.offset = 0.3 + 0.25 * s.bark;
        }
        self.bank.tune(sr, self.pitch);
        self.thump = 1.0;
        self.thump_k = t60_gain(sr, 0.012);
        self.thump_amp = 0.03 * s.bell * v * v;
        self.thump_lp.set(sr, 2500.0, 0.7);
        self.thump_lp.reset();
        self.setup_release(s, 400.0);
    }

    fn start_tape(&mut self, engine: usize, s: &NoteSetup) {
        let sr = s.sr;
        let key = self.key as f32;
        self.cents = self.rng.bi() * (1.0 + 4.0 * s.wow);
        self.base_hz = key_hz(key, s.a4);
        self.wob = [self.rng.uni(), self.rng.uni()];
        self.wob_rate = [0.25 + 0.35 * self.rng.uni(), 0.9 + 0.8 * self.rng.uni()];
        self.wob_depth = 2.0 + 16.0 * s.wow;
        self.vib = self.rng.uni();
        self.phase = 0.0;
        for (i, saw) in self.saws.iter_mut().enumerate() {
            saw.phase = (i as f32 * 0.37 + self.vib * 0.5).fract();
        }
        self.env = 0.0;
        self.env_target = 1.0;
        let (att, rel) = match engine {
            CHOIR => (0.13, 0.16),
            STRINGS => (0.07, 0.12),
            _ => (0.045, 0.09),
        };
        self.env_k_on = 1.0 - (-1.0 / (att * sr)).exp();
        self.env_k_off = 1.0 - (-1.0 / (rel * sr)).exp();
        let f0 = self.base_hz;
        match engine {
            CHOIR => {
                self.detune = [(-8.0f32 / 1200.0).exp2(), (7.0f32 / 1200.0).exp2(), 1.0];
                let fs = [
                    (600.0, 5.0, 1.0),
                    (1000.0, 6.0, 0.5),
                    (2400.0, 8.0, 0.16),
                    (3200.0, 9.0, 0.08),
                ];
                for (k, (hz, q, g)) in fs.iter().enumerate() {
                    // Lower voices: lower formants (men), higher: women.
                    let shift = (1.0 + (key - 60.0) / 120.0).clamp(0.8, 1.2);
                    self.formants[k].set(sr, hz * shift, *q);
                    self.form_gain[k] = *g;
                }
                self.lp.set(sr, 5500.0);
            }
            STRINGS => {
                self.detune = [(-5.0f32 / 1200.0).exp2(), (4.0f32 / 1200.0).exp2(), 1.0];
                let fs = [
                    (420.0, 1.4, 0.6),
                    (1500.0, 2.0, 0.5),
                    (3100.0, 3.0, 0.55),
                    (5200.0, 3.0, 0.2),
                ];
                for (k, (hz, q, g)) in fs.iter().enumerate() {
                    self.formants[k].set(sr, *hz, *q);
                    self.form_gain[k] = *g;
                }
                self.lp.set(sr, (f0 * 14.0).clamp(2500.0, 7500.0));
            }
            _ => {
                self.detune = [1.0; 3];
                self.breath.set(sr, f0 * 2.0, 6.0);
                self.lp.set(sr, 6000.0);
                self.thump = 1.0;
                self.thump_k = t60_gain(sr, 0.08);
                self.thump_amp = 0.12 * (0.4 + 0.6 * self.vel);
                self.thump_lp.set(sr, 2800.0, 0.8);
            }
        }
        for f in self.formants.iter_mut() {
            f.reset();
        }
        self.breath.reset();
        self.lp.z = 0.0;
        self.update_tape_pitch();
        self.setup_release(s, 900.0);
    }

    fn update_tape_pitch(&mut self) {
        let c = self.cents
            + self.wob_depth * (0.7 * fast_sin(self.wob[0]) + 0.3 * fast_sin(self.wob[1]))
            + self.vibrato_cents();
        let f = self.base_hz * self.pitch * (c / 1200.0).exp2() / self.sr;
        for i in 0..3 {
            self.dt[i] = (f * self.detune[i]).min(0.45);
        }
    }

    fn vibrato_cents(&self) -> f32 {
        let (depth, onset) = match self.engine {
            CHOIR => (7.0, 0.5),
            STRINGS => (9.0, 0.35),
            _ => (6.0, 0.25),
        };
        let fade = (self.tape_s / onset).min(1.0);
        depth * fade * fast_sin(self.vib)
    }

    /// Control-rate work (every 32 samples): tape pitch movement, the tape
    /// limit and the end of the voice. `pitch` is bend times tuning.
    pub fn control(&mut self, n: usize, pitch: f32, tape_limit: bool) {
        let dt = n as f32 / self.sr;
        if (pitch - self.pitch).abs() > 1e-6 {
            self.pitch = pitch;
            if self.is_sampled() {
                self.smp.retune(pitch);
            } else if !self.is_tape() {
                self.bank.tune(self.sr, pitch);
            }
        }
        if self.is_tape() {
            self.tape_s += dt;
            self.wob[0] = (self.wob[0] + self.wob_rate[0] * dt).fract();
            self.wob[1] = (self.wob[1] + self.wob_rate[1] * dt).fract();
            let vr = match self.engine {
                CHOIR => 4.8,
                STRINGS => 5.6,
                _ => 5.1,
            };
            self.vib = (self.vib + vr * dt).fract();
            self.update_tape_pitch();
            if tape_limit && self.tape_s > 8.0 && !self.fading {
                self.fade_out(0.25);
            }
            if self.env_target == 0.0 && self.env < 1e-5 {
                self.active = false;
            }
        } else if self.is_sampled() {
            if self.smp.finished() {
                self.active = false;
            }
        } else if self.bank.energy() < 1e-11 && self.thump < 1e-4 && self.rel < 1e-4 {
            self.active = false;
        }
    }

    /// Start a fade to silence over `secs` (stealing, switching).
    pub fn fade_out(&mut self, secs: f32) {
        if !self.fading {
            self.fading = true;
            self.fade_step = 1.0 / (secs * self.sr).max(1.0);
        }
    }

    /// The key went up (and no pedal holds it): dampers, pads, contacts.
    /// `pedal` is the sustain pedal 0..1 (half pedal damps slowly).
    pub fn release(&mut self, pedal: f32) {
        if self.is_tape() {
            if pedal < 0.5 {
                self.env_target = 0.0;
                self.rel = 1.0;
                self.rel_amp *= 0.4;
                self.damped = true;
            }
            return;
        }
        self.apply_damper(pedal);
    }

    /// Damp (or undamp) a released note for the pedal position.
    pub fn apply_damper(&mut self, pedal: f32) {
        if self.is_tape() {
            if pedal < 0.5 && !self.damped {
                self.release(pedal);
            }
            return;
        }
        if self.is_piano() && self.key >= UNDAMPED_FROM {
            return;
        }
        let ep = !self.is_piano();
        let low = self.key < 48;
        if pedal >= 0.98 {
            if self.damped {
                if self.is_sampled() {
                    self.smp.damp(self.sr, None);
                } else {
                    self.bank.undamp(self.sr, self.pitch);
                }
                self.damped = false;
            }
            return;
        }
        let was = self.damped;
        // Half pedal: the dampers only touch the strings.
        let slack = 1.0 + 14.0 * pedal * pedal;
        if self.is_sampled() {
            // The recording carries the strings; the damper takes the
            // whole note down (the bass more slowly).
            let base = if low { 0.6 } else { 0.32 };
            self.smp.damp(self.sr, Some(base * slack));
            self.damped = true;
            if !was && pedal < 0.5 {
                self.smp.release_noise();
            }
            return;
        }
        let base = if ep {
            0.12
        } else if low {
            0.45
        } else {
            0.22
        };
        let sr = self.sr;
        self.bank.damp(sr, self.pitch, |hz| {
            base * slack / (1.0 + (hz / 1500.0) * if ep { 0.3 } else { 1.0 })
        });
        self.damped = true;
        if !was && pedal < 0.5 {
            self.rel = 1.0;
        }
    }

    /// Add `n` samples: pianos to the stereo bus, the rest to the mono bus.
    pub fn render(
        &mut self,
        sl: &mut [f32],
        sr_: &mut [f32],
        mono: &mut [f32],
        n: usize,
        ctx: &SmpCtx,
    ) {
        self.age = self.age.saturating_add(n as u32);
        if self.is_sampled() {
            let (Some(set), Some(pool)) = (ctx.set, ctx.pool) else {
                self.active = false;
                return;
            };
            for i in 0..n {
                let (a, b) = self.smp.tick(set, pool, ctx.slot, ctx.offline);
                if self.smp.underrun && !self.fading {
                    // The disk was late: fade out on the last frame.
                    self.fade_out(0.006);
                }
                let g = self.step_fade();
                sl[i] += a * g;
                sr_[i] += b * g;
            }
            if self.smp.finished() {
                self.active = false;
            }
            return;
        }
        match self.engine {
            GRAND | UPRIGHT | SAMPLED => {
                let mut xs = [0.0f32; BANK_RUN];
                for i in 0..n {
                    let k = i % BANK_RUN;
                    if k == 0 {
                        self.bank.render(&mut xs[..BANK_RUN.min(n - i)]);
                    }
                    let mut x = xs[k];
                    if self.contact < 1.0 {
                        self.contact = (self.contact + self.contact_step).min(1.0);
                        let c = self.contact;
                        x *= c * c * (3.0 - 2.0 * c);
                    }
                    x += self.noises();
                    let g = self.step_fade();
                    let y = x * g;
                    sl[i] += y * self.pan.0;
                    sr_[i] += y * self.pan.1;
                }
            }
            TINE => {
                let (k, o) = (self.drive, self.offset);
                let norm = 0.32 / (k * (1.0 - soft(o) * soft(o)).max(0.2));
                let base = soft(o);
                let mut xs = [0.0f32; BANK_RUN];
                let n = n.min(mono.len());
                for (i, m) in mono.iter_mut().take(n).enumerate() {
                    let j = i % BANK_RUN;
                    if j == 0 {
                        self.bank.render(&mut xs[..BANK_RUN.min(n - i)]);
                    }
                    let x = xs[j];
                    let y = (soft(k * x + o) - base) * norm + self.noises();
                    let g = self.step_fade();
                    *m += y * g;
                }
            }
            REED => {
                let (k, c) = (self.drive, self.offset);
                let lim = 0.8 / c;
                let mut xs = [0.0f32; BANK_RUN];
                let n = n.min(mono.len());
                for (i, m) in mono.iter_mut().take(n).enumerate() {
                    let j = i % BANK_RUN;
                    if j == 0 {
                        self.bank.render(&mut xs[..BANK_RUN.min(n - i)]);
                    }
                    let x = (xs[j] * k).clamp(-lim, lim);
                    let y = x / (1.0 - c * x);
                    let (_, bp) = self.form.tick(y);
                    let y = soft((y + 0.9 * bp) * 0.8) * 0.4 + self.noises();
                    let g = self.step_fade();
                    *m += y * g;
                }
            }
            _ => self.render_tape(mono, n),
        }
    }

    fn render_tape(&mut self, mono: &mut [f32], n: usize) {
        let engine = self.engine;
        for m in mono.iter_mut().take(n) {
            self.env += (self.env_target - self.env)
                * if self.env_target > self.env {
                    self.env_k_on
                } else {
                    self.env_k_off
                };
            let y = match engine {
                CHOIR | STRINGS => {
                    let a = self.saws[0].tick(self.dt[0]);
                    let b = self.saws[1].tick(self.dt[1]);
                    let c = self.saws[2].tick(self.dt[2]);
                    let breath = if engine == CHOIR {
                        self.rng.bi() * 0.06
                    } else {
                        0.0
                    };
                    let x = (a + b + 0.8 * c) * 0.33 + breath;
                    let mut f = 0.0;
                    for k in 0..4 {
                        f += self.formants[k].tick(x).1 * self.form_gain[k];
                    }
                    let raw = self.lp.tick(x);
                    if engine == CHOIR {
                        f * 0.55 + raw * 0.08
                    } else {
                        f * 0.35 + raw * 0.32
                    }
                }
                _ => {
                    let p = self.phase;
                    self.phase = (p + self.dt[0]).fract();
                    let s1 = fast_sin(p);
                    let s2 = fast_sin(2.0 * p);
                    let s3 = fast_sin(3.0 * p);
                    let noise = self.rng.bi();
                    let (_, air) = self.breath.tick(noise);
                    let x = s1 + 0.14 * s2 + 0.05 * s3 + 0.1 * air + 0.012 * self.lp.tick(noise);
                    x * 0.3
                }
            };
            let y = y * self.env + self.noises();
            let g = self.step_fade();
            *m += y * g;
        }
    }

    #[inline]
    fn step_fade(&mut self) -> f32 {
        if self.fading {
            self.fade -= self.fade_step;
            if self.fade <= 0.0 {
                self.fade = 0.0;
                self.active = false;
            }
        }
        self.fade * self.gain
    }

    #[inline]
    fn noises(&mut self) -> f32 {
        let mut y = 0.0;
        if self.thump > 1e-4 {
            let nz = self.rng.bi();
            y += self.thump_lp.tick(nz).0 * self.thump * self.thump_amp / self.gain.max(1e-3);
            self.thump *= self.thump_k;
        }
        if self.rel > 1e-4 {
            let nz = self.rng.bi();
            y += self.rel_lp.tick(nz) * self.rel * self.rel_amp / self.gain.max(1e-3);
            self.rel *= self.rel_k;
        }
        y
    }
}

#[cfg(test)]
mod bank_tests {
    use super::*;

    /// A run through `render` gives `tick`'s samples, to the bit.
    #[test]
    fn render_matches_tick() {
        let make = || {
            let mut b = Bank::new();
            for k in 0..61 {
                let w = 0.003 + 0.0137 * k as f32;
                b.add_at(
                    w,
                    1.0 / (1.0 + k as f32),
                    0.5 + 0.03 * k as f32,
                    0.1 * k as f32,
                );
            }
            b.tune(48_000.0, 1.0);
            b
        };
        let (mut a, mut b) = (make(), make());
        let want: Vec<u32> = (0..1000).map(|_| a.tick().to_bits()).collect();
        let mut got = vec![0.0f32; 1000];
        for part in got.chunks_mut(77) {
            b.render(part);
        }
        let got: Vec<u32> = got.iter().map(|x| x.to_bits()).collect();
        assert_eq!(want, got);
    }
}

//! The drone engine: up to eight held notes, each with four layers
//! (breathing overtones, a sub tone, tuned air and bowed metal), a global
//! wind, a slow tide, generative events (distant hits, chimes, swells),
//! the filter and the effects.
//!
//! Everything random comes from the Seed: the global walks are seeded when
//! the seed is first seen (and on reset), each note from the seed, its key
//! and how many notes came before it. Control values are renewed every 32
//! samples counted from the start, never from a block border, so any block
//! size, live or offline, renders the same samples.
// The layers walk small parallel arrays by partial and mode index.
#![allow(clippy::needless_range_loop)]
use super::dsp::*;
use super::fx::{Effects, FxParams, MAX_SLICE};
use super::params::*;
use crate::dsp::db_to_gain;
use crate::plugin::{Note, NoteKind, Transport};

/// Samples between control updates.
pub const CTL: u32 = 32;
/// Partials per note.
pub const NP: usize = 16;
/// Metal modes per note.
pub const NM: usize = 6;
/// Notes that may sound at once.
pub const PLAYING: usize = 8;
/// Voice slots (the extra ones let stolen notes fade out).
pub const NV: usize = 10;

// Layer gains, set by measurement (see the level tests).
const HARM_GAIN: f32 = 0.16;
const SUB_GAIN: f32 = 0.30;
const AIR_GAIN: f32 = 0.16;
const WIND_GAIN: f32 = 0.20;
const METAL_GAIN: f32 = 0.22;
const HIT_GAIN: f32 = 0.55;
const CHIME_GAIN: f32 = 0.18;
/// Sets the default patch at about -14 dBFS RMS with a three-note chord.
const OUT_TRIM_DB: f32 = 3.7;
/// How much of the other side each side of a note hears.
const BLEND: f32 = 0.3;

/// Overtone ratios and weights for each spectrum.
struct Spectrum {
    ratio: [f32; NP],
    weight: [f32; NP],
    /// Fixed detune in cents (Organum's doubled voices).
    cents: [f32; NP],
}

const fn harmonic() -> [f32; NP] {
    let mut r = [0.0; NP];
    let mut k = 0;
    while k < NP {
        r[k] = (k + 1) as f32;
        k += 1;
    }
    r
}

const fn odd() -> [f32; NP] {
    let mut r = [0.0; NP];
    let mut k = 0;
    while k < NP {
        r[k] = (2 * k + 1) as f32;
        k += 1;
    }
    r
}

static SPECTRA_TABLE: [Spectrum; 5] = [
    Spectrum {
        ratio: harmonic(),
        weight: [1.0; NP],
        cents: [0.0; NP],
    },
    Spectrum {
        ratio: odd(),
        weight: [1.0; NP],
        cents: [0.0; NP],
    },
    // Organum: octaves and fifths, the lower ones doubled a few cents
    // apart like a choir of fifths.
    Spectrum {
        ratio: [
            1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0,
        ],
        weight: [
            1.0, 1.0, 0.9, 0.9, 0.8, 0.8, 0.7, 0.6, 0.5, 0.4, 0.8, 0.8, 0.7, 0.7, 0.6, 0.6,
        ],
        cents: [
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 7.0, -6.0, 5.0, -8.0, 6.0, -5.0,
        ],
    },
    // Stretched: k^1.045, the slow shimmer of a piano string or a bell.
    Spectrum {
        ratio: [
            1.0, 2.063, 3.149, 4.256, 5.377, 6.512, 7.658, 8.815, 9.981, 11.157, 12.342, 13.535,
            14.735, 15.943, 17.158, 18.379,
        ],
        weight: [1.0; NP],
        cents: [0.0; NP],
    },
    Spectrum {
        ratio: harmonic(),
        weight: [1.0; NP],
        cents: [0.0; NP],
    },
];
const CHOIR: usize = 4;

/// Metal mode ratios (to twice the note) and ring time (seconds).
const METAL_RATIOS: [[f32; NM]; 3] = [
    // Singing bowl.
    [1.0, 2.72, 5.12, 8.21, 11.9, 16.2],
    // Church bell partials over the hum: hum, prime, tierce, quint,
    // nominal, superquint.
    [0.5, 1.0, 1.183, 1.506, 2.0, 2.514],
    // Plate.
    [1.0, 1.594, 2.136, 2.653, 2.918, 3.598],
];
const METAL_RING: [f32; 4] = [6.0, 7.0, 3.0, 2.2];
/// Each mode's place in the stereo field (-1 left .. 1 right).
const MODE_PAN: [f32; NM] = [-0.2, 0.5, -0.6, 0.3, -0.4, 0.7];

/// One held note.
pub struct Voice {
    pub active: bool,
    pub key: u8,
    /// Sounding as held (key down, sustain or Hold); false once released.
    pub gate: bool,
    /// The physical key is down.
    pub down: bool,
    stolen: bool,
    pub order: u64,
    vel: f32,
    rng: Rng,
    /// The bow's own noise (the layers are rendered one after the other,
    /// so each needs its own source to stay independent of block sizes).
    bow_rng: Rng,
    /// Attack position 0..1 (smoothstep), or the release level.
    att_x: f32,
    pub gain: f32,
    // Overtones.
    ph_a: [f32; NP],
    ph_b: [f32; NP],
    inc_a: [f32; NP],
    inc_b: [f32; NP],
    pub amp: [f32; NP],
    damp: [f32; NP],
    pub freq: [f32; NP],
    /// Whether a group of eight partials sounds (else it is skipped).
    lane_on: [bool; NP / 8],
    breath: [Walk; NP],
    drift: [Walk; NP],
    beat: [Walk; NP],
    // Sub.
    sub_ph: f32,
    sub_inc: f32,
    pub sub_amp: f32,
    sub_d: f32,
    sub_w: f32,
    pub sub_freq: f32,
    sub_walk: Walk,
    // Air tuned to the note.
    air: [Svf; 2],
    air_c: [[f32; 4]; 2],
    air_walk: [Walk; 3],
    air_amp: [f32; 2],
    air_d: [f32; 2],
    air_on: bool,
    // Metal.
    pub modes: [Mode; NM],
    pub mode_freq: [f32; NM],
    mode_w: [f32; NM],
    mode_walk: [Walk; NM],
    bow_walk: Walk,
    bow: f32,
    bow_d: f32,
    metal_amp: f32,
    metal_d: f32,
    metal_live: bool,
    nmodes: usize,
    tuned: (f32, usize, u32),
    pub f0: f32,
}

impl Voice {
    fn new() -> Self {
        let mut rng = Rng::new(1);
        let w = Walk::new(&mut rng);
        Voice {
            active: false,
            key: 0,
            gate: false,
            down: false,
            stolen: false,
            order: 0,
            vel: 1.0,
            rng,
            bow_rng: Rng::new(2),
            att_x: 0.0,
            gain: 0.0,
            ph_a: [0.0; NP],
            ph_b: [0.0; NP],
            inc_a: [0.0; NP],
            inc_b: [0.0; NP],
            amp: [0.0; NP],
            damp: [0.0; NP],
            freq: [0.0; NP],
            lane_on: [false; NP / 8],
            breath: [w; NP],
            drift: [w; NP],
            beat: [w; NP],
            sub_ph: 0.0,
            sub_inc: 0.0,
            sub_amp: 0.0,
            sub_d: 0.0,
            sub_w: 0.0,
            sub_freq: 0.0,
            sub_walk: w,
            air: [Svf::default(); 2],
            air_c: [[0.0; 4]; 2],
            air_walk: [w; 3],
            air_amp: [0.0; 2],
            air_d: [0.0; 2],
            air_on: false,
            modes: [Mode::default(); NM],
            mode_freq: [0.0; NM],
            mode_w: [0.0; NM],
            mode_walk: [w; NM],
            bow_walk: w,
            bow: 0.0,
            bow_d: 0.0,
            metal_amp: 0.0,
            metal_d: 0.0,
            metal_live: false,
            nmodes: 0,
            tuned: (0.0, usize::MAX, 0),
            f0: 0.0,
        }
    }

    /// Start (or restart) the note: a fresh life from `seed`.
    fn start(&mut self, key: u8, vel: f32, seed: u32, order: u64) {
        let restart = self.active && self.key == key && !self.stolen;
        self.key = key;
        self.vel = vel;
        self.gate = true;
        self.down = true;
        self.stolen = false;
        self.order = order;
        if restart {
            // The same key again while it fades: rise from where it is.
            let g = self.gain.clamp(0.0, 1.0);
            self.att_x = 0.5 - ((1.0 - 2.0 * g).asin() / 3.0).sin();
            return;
        }
        self.active = true;
        self.att_x = 0.0;
        self.gain = 0.0;
        self.rng = Rng::new(seed ^ hash32(key as u32 + 0x51ed_270b) ^ hash32(order as u32));
        self.bow_rng = Rng::new(self.rng.0 ^ 0x5bd1_e995);
        let rng = &mut self.rng;
        for k in 0..NP {
            self.breath[k] = Walk::new(rng);
            self.drift[k] = Walk::new(rng);
            self.beat[k] = Walk::new(rng);
            self.ph_a[k] = rng.unit();
            self.ph_b[k] = self.ph_a[k];
            self.amp[k] = 0.0;
            self.damp[k] = 0.0;
        }
        self.sub_walk = Walk::new(rng);
        for w in self.air_walk.iter_mut() {
            *w = Walk::new(rng);
        }
        for w in self.mode_walk.iter_mut() {
            *w = Walk::new(rng);
        }
        self.bow_walk = Walk::new(rng);
        self.sub_ph = 0.0;
        self.sub_amp = 0.0;
        self.sub_d = 0.0;
        self.sub_w = 0.0;
        self.air = [Svf::default(); 2];
        self.air_amp = [0.0; 2];
        self.air_d = [0.0; 2];
        for m in self.modes.iter_mut() {
            m.reset();
        }
        self.bow = 0.0;
        self.bow_d = 0.0;
        self.metal_amp = 0.0;
        self.metal_d = 0.0;
        self.tuned = (0.0, usize::MAX, 0);
    }

    fn release(&mut self) {
        if self.gate {
            self.gate = false;
            self.att_x = self.gain;
        }
    }

    /// Fade out fast (stolen, choked, all notes off).
    fn steal(&mut self) {
        if self.active {
            self.release();
            self.stolen = true;
            self.gate = false;
        }
    }

    /// Whether it is (nearly) silent and done.
    fn quiet(&self) -> bool {
        !self.gate && self.gain < 1e-4
    }
}

/// Values worked out from the parameters once per control update.
#[derive(Clone, Copy, Default)]
struct Frame {
    evo: f32,
    dark: f32,
    density: f32,
    motion: f32,
    attack_s: f32,
    release_s: f32,
    octave: f32,
    harm: f32,
    spectrum: usize,
    sub: f32,
    sub_ratio: f32,
    air: f32,
    tune: f32,
    metal: f32,
    metal_kind: usize,
    events: f32,
    event_kind: usize,
    event_mean: f32,
}

/// A distant hit: a falling low thump with a short noise burst.
#[derive(Default)]
struct Hit {
    ph: f32,
    f: f32,
    f_end: f32,
    drop: f32,
    amp: f32,
    dec: f32,
    noise: f32,
    ndec: f32,
    lp: f32,
    pan: f32,
}

/// A slow swell: up over `rise` seconds, back over `fall`.
#[derive(Default)]
struct Swell {
    t: f32,
    rise: f32,
    fall: f32,
    peak: f32,
    pub v: f32,
}

impl Swell {
    fn step(&mut self, dt: f32) {
        if self.peak <= 0.0 {
            self.v = 0.0;
            return;
        }
        self.t += dt;
        self.v = if self.t < self.rise {
            self.peak * 0.5 * (1.0 - (std::f32::consts::PI * self.t / self.rise).cos())
        } else if self.t < self.rise + self.fall {
            let u = (self.t - self.rise) / self.fall;
            self.peak * 0.5 * (1.0 + (std::f32::consts::PI * u).cos())
        } else {
            self.peak = 0.0;
            0.0
        };
    }
}

/// What the display shows besides the voices.
pub struct Life {
    /// Recent level of each layer (harmonic, sub, air, metal, events), RMS.
    pub layers: [f32; 5],
    sq: [f32; 5],
    /// Brightness and level history, one point a second.
    pub hist_bright: [f32; 64],
    pub hist_level: [f32; 64],
    /// The event (0 none, 1 hit, 2 chime, 3 swell) in each history second.
    pub hist_event: [u8; 64],
    pub head: usize,
    hist_left: f32,
    pending_event: u8,
    pub last_event: u8,
    pub last_event_age: f32,
    pub events: u32,
    pub swell: f32,
    pub tide: f32,
    pub bright: f32,
}

pub struct Engine {
    sr: f32,
    inv_sr: f32,
    pub voices: [Voice; NV],
    ctl_left: u32,
    /// Samples rendered since the start (or reset).
    pub counter: u64,
    order: u64,
    seed: u32,
    /// The Seed parameter as last seen.
    want_seed: u32,
    rng: Rng,
    /// Noise for the wind and the hits (apart from the life's choices).
    noise: Rng,
    hit_noise: Rng,
    /// When everything that sounded will have died away (samples).
    silent_at: u64,
    wind_on: bool,
    hit_on: bool,
    sustain: bool,
    hold: bool,
    wheel: f32,
    bend: f32,
    bend_target: f32,
    fr: Frame,
    // Global walks.
    bright: Walk,
    layer_walk: [Walk; 4],
    layer_g: [f32; 4],
    wind_walk: Walk,
    gust: Walk,
    formant: [Walk; 2],
    f1: f32,
    f2: f32,
    tide_ph: f64,
    tide_period: f32,
    tide: f32,
    activity: f32,
    // The filter.
    filt: [Svf; 2],
    filt_c: [f32; 4],
    // Global wind.
    wind: [Svf; 2],
    wind_c: [f32; 4],
    wind_amp: f32,
    wind_d: f32,
    wind_low: f32,
    wind_norm: f32,
    // Events.
    next_event: f32,
    hit: Hit,
    swell: Swell,
    rust: [f32; NM],
    pub life: Life,
    fx: Option<Effects>,
    far: [[f32; MAX_SLICE]; 2],
    pub tail_s: f32,
}

#[inline]
fn wrap1(x: f32) -> f32 {
    if x >= 1.0 {
        x - 1.0
    } else {
        x
    }
}

fn note_hz(semis: f32) -> f32 {
    440.0 * ((semis - 69.0) / 12.0).exp2()
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        Engine::new_inner(sr, Some(Effects::new(sr)))
    }

    /// An engine without its own effects (no tape, age, width or space):
    /// for a host instrument that has its own. The output level still
    /// applies, and distant events are mixed in dry at half level.
    pub fn new_dry(sr: f32) -> Self {
        Engine::new_inner(sr, None)
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    /// Back to the start: silence, and the seed's life from the top.
    /// Allocates nothing (the effects' buffers are kept).
    pub fn reset(&mut self) {
        let mut fx = self.fx.take();
        if let Some(f) = fx.as_mut() {
            f.reset();
        }
        *self = Engine::new_inner(self.sr, fx);
    }

    fn new_inner(sr: f32, fx: Option<Effects>) -> Self {
        let mut rng = Rng::new(1);
        let w = Walk::new(&mut rng);
        Engine {
            sr,
            inv_sr: 1.0 / sr,
            voices: std::array::from_fn(|_| Voice::new()),
            ctl_left: 0,
            counter: 0,
            order: 0,
            seed: u32::MAX,
            want_seed: 1,
            rng,
            noise: Rng::new(0x1234_5678),
            hit_noise: Rng::new(0x8765_4321),
            silent_at: 0,
            wind_on: false,
            hit_on: false,
            sustain: false,
            hold: false,
            wheel: 0.0,
            bend: 0.0,
            bend_target: 0.0,
            fr: Frame::default(),
            bright: w,
            layer_walk: [w; 4],
            layer_g: [1.0; 4],
            wind_walk: w,
            gust: w,
            formant: [w; 2],
            f1: 500.0,
            f2: 1500.0,
            tide_ph: 0.0,
            tide_period: 60.0,
            tide: 0.0,
            activity: 0.0,
            filt: [Svf::default(); 2],
            filt_c: svf_coefs(sr, 8000.0, 1.4),
            wind: [Svf::default(); 2],
            wind_c: svf_coefs(sr, 400.0, 0.8),
            wind_amp: 0.0,
            wind_d: 0.0,
            wind_low: 0.0,
            wind_norm: 1.0,
            next_event: -1.0,
            hit: Hit::default(),
            swell: Swell::default(),
            rust: [1.0, 1.7, 2.3, 3.1, 4.2, 5.5],
            life: Life {
                layers: [0.0; 5],
                sq: [0.0; 5],
                hist_bright: [0.0; 64],
                hist_level: [0.0; 64],
                hist_event: [0; 64],
                head: 0,
                hist_left: 1.0,
                pending_event: 0,
                last_event: 0,
                last_event_age: 99.0,
                events: 0,
                swell: 0.0,
                tide: 0.0,
                bright: 0.0,
            },
            fx,
            far: [[0.0; MAX_SLICE]; 2],
            tail_s: 0.0,
        }
    }

    /// Voices sounding now.
    pub fn sounding(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// Seed the global life (walks, tide, events, the rusted metal).
    fn reseed(&mut self, seed: u32) {
        self.seed = seed;
        self.rng = Rng::new(seed.wrapping_mul(0x2f6b_1d35) ^ 0x6a09_e667);
        self.noise = Rng::new(seed ^ 0x3c6e_f372);
        self.hit_noise = Rng::new(seed ^ 0xa54f_f53a);
        let rng = &mut self.rng;
        self.bright = Walk::new(rng);
        for w in self.layer_walk.iter_mut() {
            *w = Walk::new(rng);
        }
        self.wind_walk = Walk::new(rng);
        self.gust = Walk::new(rng);
        for w in self.formant.iter_mut() {
            *w = Walk::new(rng);
        }
        self.tide_ph = rng.unit() as f64;
        self.tide_period = 40.0 + 40.0 * rng.unit();
        self.next_event = -1.0;
        let mut r = [0.0f32; NM];
        for (k, x) in r.iter_mut().enumerate() {
            *x = 1.0 + k as f32 * 0.9 + 0.8 * rng.unit();
        }
        self.rust = r;
    }

    fn frame(v: &[f32]) -> Frame {
        let p = |i: usize| v[i] * 0.01;
        let lvl = |i: usize| p(i).max(0.0).powf(1.5);
        Frame {
            evo: p(EVOLUTION),
            dark: p(DARKNESS),
            density: p(DENSITY),
            motion: p(MOTION),
            attack_s: v[ATTACK] * 0.001,
            release_s: v[RELEASE] * 0.001,
            octave: 12.0 * (v[OCTAVE].round() - 2.0),
            harm: lvl(HARMONIC),
            spectrum: (v[SPECTRUM].round() as usize).min(SPECTRA.len() - 1),
            sub: lvl(SUB),
            sub_ratio: if v[SUB_OCT] >= 0.5 { 0.25 } else { 0.5 },
            air: lvl(AIR),
            tune: p(AIR_TUNE),
            metal: lvl(METAL),
            metal_kind: (v[METAL_KIND].round() as usize).min(METALS.len() - 1),
            events: lvl(EVENTS),
            event_kind: (v[EVENT_KIND].round() as usize).min(EVENT_KINDS.len() - 1),
            event_mean: v[EVENT_RATE] * 0.001,
        }
    }

    // ---------------------------------------------------------- notes

    fn note(&mut self, n: &Note) {
        match n.kind {
            NoteKind::On { key, velocity } => self.note_on(key, velocity),
            NoteKind::Off { key, .. } => {
                for v in self.voices.iter_mut() {
                    if v.active && v.key == key && v.down {
                        v.down = false;
                        if !self.hold && !self.sustain {
                            v.release();
                        }
                    }
                }
            }
            NoteKind::Choke { key } => {
                for v in self.voices.iter_mut() {
                    if v.key == key {
                        v.down = false;
                        v.steal();
                    }
                }
            }
            NoteKind::AllOff { .. } => {
                for v in self.voices.iter_mut() {
                    v.down = false;
                    v.steal();
                }
            }
            NoteKind::Bend(b) => self.bend_target = 2.0 * b.clamp(-1.0, 1.0),
            NoteKind::Pressure(_) | NoteKind::PolyPressure { .. } | NoteKind::Program(_) => {}
            NoteKind::Cc(1, x) => self.wheel = x.clamp(0.0, 1.0),
            NoteKind::Cc(64, x) => {
                let on = x >= 0.5;
                if self.sustain && !on {
                    self.sustain = false;
                    self.release_unheld();
                }
                self.sustain = on;
            }
            NoteKind::Cc(..) => {}
        }
    }

    /// Release every voice whose key is up (Hold or the pedal let go).
    fn release_unheld(&mut self) {
        if self.hold || self.sustain {
            return;
        }
        for v in self.voices.iter_mut() {
            if v.active && !v.down {
                v.release();
            }
        }
    }

    /// A note out of silence starts the life from the top, exactly as a
    /// new instance would: whatever ran before (an idle plugin waiting for
    /// the host to play) does not change what follows.
    fn fresh_start(&mut self) {
        let keep = (
            self.sustain,
            self.hold,
            self.wheel,
            self.bend,
            self.bend_target,
            self.want_seed,
        );
        self.reset();
        (
            self.sustain,
            self.hold,
            self.wheel,
            self.bend,
            self.bend_target,
            self.want_seed,
        ) = keep;
        self.bend = self.bend_target;
        self.reseed(self.want_seed);
        self.ctl_left = 0;
    }

    pub fn idle(&self) -> bool {
        !self.voices.iter().any(|v| v.active) && !self.hit_on && self.counter >= self.silent_at
    }

    fn note_on(&mut self, key: u8, vel: f32) {
        if self.idle() {
            self.fresh_start();
        }
        let latched = self.hold || self.sustain;
        if latched && !self.voices.iter().any(|v| v.active && v.down) {
            // A new chord after the hands left the keys: the held one goes.
            for v in self.voices.iter_mut() {
                if v.active && v.gate && v.key != key {
                    v.release();
                }
            }
        }
        self.order += 1;
        let order = self.order;
        let seed = self.seed.wrapping_mul(0x9e37_79b9);
        let vel = vel.clamp(0.0, 1.0);
        // The same key fading: take it again.
        if let Some(v) = self
            .voices
            .iter_mut()
            .find(|v| v.active && v.key == key && !v.stolen)
        {
            v.start(key, vel, seed, order);
            return;
        }
        let playing = self.voices.iter().filter(|v| v.active && !v.stolen).count();
        if playing >= PLAYING {
            // Steal: the quietest released note, else the oldest.
            let victim = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.active && !v.stolen)
                .min_by(|(_, a), (_, b)| {
                    let ka = (a.gate, if a.gate { a.order as f32 } else { a.gain });
                    let kb = (b.gate, if b.gate { b.order as f32 } else { b.gain });
                    ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i);
            if let Some(i) = victim {
                self.voices[i].steal();
            }
        }
        let slot = self
            .voices
            .iter()
            .position(|v| !v.active)
            .or_else(|| {
                // Every slot busy: the quietest fading one.
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.stolen || !v.gate)
                    .min_by(|(_, a), (_, b)| {
                        a.gain
                            .partial_cmp(&b.gain)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);
        let v = &mut self.voices[slot];
        v.active = false;
        v.start(key, vel, seed, order);
    }

    // ---------------------------------------------------------- control

    /// The control update at `at` samples into the block.
    fn control(&mut self, values: &[f32], t: &Transport, at: usize) {
        let fr = Engine::frame(values);
        self.fr = fr;
        let hold = values[HOLD] >= 0.5;
        if self.hold && !hold {
            self.hold = false;
            self.release_unheld();
        }
        self.hold = hold;
        let sr = self.sr;
        let dt = CTL as f32 * self.inv_sr;
        self.bend += (self.bend_target - self.bend) * 0.15;

        // ---- global walks
        let e = fr.evo;
        let slow = 120.0 - 100.0 * e;
        let rng = &mut self.rng;
        let bright = self.bright.step(rng, dt, slow) * 2.0 - 1.0;
        for k in 0..4 {
            let w = self.layer_walk[k].step(rng, dt, slow * (0.8 + 0.15 * k as f32));
            self.layer_g[k] = db_to_gain(e * 6.0 * (2.0 * w - 1.0));
        }
        let wind_w = self.wind_walk.step(rng, dt, 14.0 - 8.0 * e);
        let gust = self.gust.step(rng, dt, 5.0 - 3.0 * e);
        let fa = self.formant[0].step(rng, dt, 9.0 - 6.0 * e);
        let fb = self.formant[1].step(rng, dt, 11.0 - 7.0 * e);
        self.f1 = 280.0 * (fa * 1.6).exp2();
        self.f2 = 800.0 * (fb * 1.6).exp2();

        // ---- the tide
        let bars = SYNC_BARS[(values[SYNC].round() as usize).min(SYNC_BARS.len() - 1)];
        match t.beats {
            Some(b) if bars > 0.0 && t.playing => {
                let beat = b + at as f64 / sr as f64 * t.bpm() / 60.0;
                self.tide_ph = (beat / (4.0 * bars)).rem_euclid(1.0);
            }
            _ => {
                let period = if bars > 0.0 {
                    (bars * 4.0 * 60.0 / t.bpm()) as f32
                } else {
                    self.tide_period
                };
                self.tide_ph += (dt / period.max(0.5)) as f64;
                if self.tide_ph >= 1.0 {
                    self.tide_ph -= 1.0;
                    // A new length each cycle, so the tide never repeats.
                    self.tide_period = (90.0 - 70.0 * e) * (0.7 + 0.6 * self.rng.unit());
                }
            }
        }
        self.tide = sin_t(self.tide_ph as f32);
        let tide = self.tide * fr.motion;

        // ---- events
        let active = self.voices.iter().any(|v| v.active && v.gate);
        if fr.events > 0.0 && self.activity > 0.05 && active {
            if self.next_event < 0.0 {
                self.next_event = 1.0 + self.rng.exp_time(fr.event_mean * 0.6);
            }
            self.next_event -= dt;
            if self.next_event <= 0.0 {
                self.fire_event(&fr);
                self.next_event = (self.rng.exp_time(fr.event_mean)).max(0.3 * fr.event_mean);
            }
        }
        self.swell.step(dt);
        let swell = (self.swell.v + self.wheel).min(1.0);
        self.life.last_event_age += dt;

        // ---- the voices (those that went quiet are done)
        for v in self.voices.iter_mut() {
            if v.active && v.quiet() {
                v.active = false;
                v.stolen = false;
            }
        }
        let fx = fx_params(values);
        self.tail_s = fr.release_s + Effects::tail_s(&fx) + METAL_RING[fr.metal_kind] + 3.0;
        if self.hit_on || self.voices.iter().any(|v| v.active) {
            self.silent_at = self.counter + (self.tail_s * sr) as u64;
        }
        let lowest = self
            .voices
            .iter()
            .filter(|v| v.active && v.gate)
            .map(|v| v.key)
            .min()
            .or_else(|| {
                self.voices
                    .iter()
                    .filter(|v| v.active && !v.stolen)
                    .map(|v| v.key)
                    .min()
            });
        let g = GlobalCtl {
            fr,
            bend: self.bend,
            bright,
            tide,
            swell,
            layer: self.layer_g,
            f1: self.f1,
            f2: self.f2,
            rust: self.rust,
            lowest,
            dt,
            sr,
        };
        let mut act = 0.0f32;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.control(&g);
            act += v.gain * (0.55 + 0.45 * v.vel);
        }
        self.activity = act.min(1.0);

        // ---- filter
        let oct = bright * e * 0.8 + tide * 0.8 + swell * 1.5 - (fr.dark - 0.5) * 0.6;
        let fc = (values[CUTOFF] * oct.exp2()).clamp(40.0, 0.45 * sr);
        let k = 2.0 - 1.9 * values[RESONANCE] * 0.01;
        self.filt_c = svf_coefs(sr, fc, k);

        // ---- wind
        let wfc = 120.0 * (wind_w * 3.6 - fr.dark * 1.2 + swell * 0.8).exp2();
        let wk = 0.9;
        self.wind_c = svf_coefs(sr, wfc, wk);
        self.wind_norm = (wk * sr / (std::f32::consts::PI * wfc)).sqrt() * 1.732;
        self.wind_low = 0.25 + 1.5 * fr.dark;
        let gd = 0.3 + 0.6 * e;
        let gust_g = (1.0 - gd) * 0.7 + gd * (0.1 + 1.3 * gust * gust);
        let target =
            fr.air * (1.0 - fr.tune) * self.layer_g[2] * self.activity * gust_g * WIND_GAIN;
        self.wind_d = (target - self.wind_amp) / CTL as f32;
        self.wind_on = self.wind_amp > 0.0 || target > 0.0;
        let h = &mut self.hit;
        if h.amp < 1e-6 {
            h.amp = 0.0;
        }
        if h.noise < 1e-6 {
            h.noise = 0.0;
        }
        self.hit_on = h.amp > 0.0 || h.noise > 0.0;

        // ---- display history
        self.life.swell = swell;
        self.life.tide = self.tide;
        self.life.bright = bright;
        self.life.hist_left -= dt;
        if self.life.hist_left <= 0.0 {
            self.life.hist_left += 1.0;
            self.push_history();
        }
    }

    fn push_history(&mut self) {
        let l = &mut self.life;
        let h = (l.head + 1) % 64;
        // Brightness: the amplitude-weighted mean partial (log2 Hz).
        let (mut a, mut b) = (0.0f32, 0.0f32);
        for v in self.voices.iter().filter(|v| v.active) {
            for k in 0..NP {
                if v.amp[k] > 0.0 && v.freq[k] > 0.0 {
                    a += v.amp[k] * v.freq[k].log2();
                    b += v.amp[k];
                }
            }
        }
        l.hist_bright[h] = if b > 1e-9 {
            ((a / b - 5.0) / 8.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let total: f32 = l.layers.iter().map(|x| x * x).sum::<f32>().sqrt();
        l.hist_level[h] = ((20.0 * total.max(1e-6).log10() + 60.0) / 60.0).clamp(0.0, 1.0);
        l.hist_event[h] = l.pending_event;
        l.pending_event = 0;
        l.head = h;
    }

    fn fire_event(&mut self, fr: &Frame) {
        let kind = match fr.event_kind {
            1 => 1,
            2 => 2,
            3 => 3,
            _ => {
                let x = self.rng.unit();
                if x < 0.4 {
                    1
                } else if x < 0.75 {
                    2
                } else {
                    3
                }
            }
        };
        let rng = &mut self.rng;
        match kind {
            1 => {
                let low = self
                    .voices
                    .iter()
                    .filter(|v| v.active && v.gate)
                    .map(|v| v.f0)
                    .fold(f32::MAX, f32::min);
                let mut f = if low < f32::MAX { low } else { 55.0 };
                while f > 70.0 {
                    f *= 0.5;
                }
                while f < 35.0 {
                    f *= 2.0;
                }
                let h = &mut self.hit;
                h.f_end = f;
                h.f = f * 2.2;
                h.drop = (-1.0 / (0.06 * self.sr)).exp();
                h.amp += fr.events * (0.6 + 0.4 * rng.unit()) * HIT_GAIN;
                let t60 = 1.6 + 1.4 * rng.unit();
                h.dec = 10f32.powf(-3.0 / (t60 * self.sr));
                h.noise += fr.events * 0.8 * HIT_GAIN;
                h.ndec = 10f32.powf(-3.0 / (0.25 * self.sr));
                h.pan = rng.bi() * 0.6;
                self.hit_on = true;
            }
            2 => {
                let n = self.voices.iter().filter(|v| v.active && v.gate).count();
                if n > 0 {
                    let pick = ((rng.unit() * n as f32) as usize).min(n - 1);
                    let strikes = 1 + (rng.unit() * 2.99) as usize;
                    let amps: [f32; 3] = [rng.unit(), rng.unit(), rng.unit()];
                    let modes: [f32; 3] = [rng.unit(), rng.unit(), rng.unit()];
                    if let Some(v) = self
                        .voices
                        .iter_mut()
                        .filter(|v| v.active && v.gate)
                        .nth(pick)
                    {
                        let nm = v.nmodes.max(2);
                        for s in 0..strikes {
                            let m = ((modes[s] * nm as f32) as usize).min(nm - 1);
                            v.modes[m].strike(fr.events * CHIME_GAIN * (0.4 + 0.6 * amps[s]));
                        }
                        v.metal_live = true;
                    }
                }
            }
            _ => {
                let s = &mut self.swell;
                s.t = 0.0;
                s.rise = 3.0 + 5.0 * rng.unit();
                s.fall = 5.0 + 7.0 * rng.unit();
                s.peak = (fr.events * (0.6 + 0.4 * rng.unit())).min(1.0);
            }
        }
        self.life.events = self.life.events.wrapping_add(1);
        self.life.last_event = kind;
        self.life.last_event_age = 0.0;
        self.life.pending_event = kind;
    }

    // ---------------------------------------------------------- audio

    /// Render `n` samples of the layers into `l`, `r` (added) and the
    /// distant events into `far`.
    fn render(&mut self, pos: usize, n: usize, l: &mut [f32], r: &mut [f32]) {
        let (l, r) = (&mut l[pos..pos + n], &mut r[pos..pos + n]);
        let mut sq = [0.0f32; 5];
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.render(l, r, &mut sq);
        }
        // The global wind.
        if self.wind_on {
            let c = self.wind_c;
            for i in 0..n {
                self.wind_amp = (self.wind_amp + self.wind_d).max(0.0);
                let g = self.wind_amp;
                let mut y = [0.0f32; 2];
                for (ch, out) in y.iter_mut().enumerate() {
                    let x = self.noise.bi();
                    let (lo, band) = self.wind[ch].tick(x, &c);
                    *out = (band * self.wind_norm + lo * self.wind_low) * g;
                }
                l[i] += y[0] + BLEND * y[1];
                r[i] += y[1] + BLEND * y[0];
                sq[2] += 0.5 * (y[0] * y[0] + y[1] * y[1]);
            }
        }
        // The filter.
        let c = self.filt_c;
        for i in 0..n {
            l[i] = self.filt[0].tick(l[i], &c).0;
            r[i] = self.filt[1].tick(r[i], &c).0;
        }
        // Distant hits.
        let h = &mut self.hit;
        if self.hit_on {
            let (pl, pr) = (0.5 - 0.5 * h.pan, 0.5 + 0.5 * h.pan);
            let lp_a = 1.0 - (-std::f32::consts::TAU * 250.0 * self.inv_sr).exp();
            for i in 0..n {
                h.f = h.f_end + (h.f - h.f_end) * h.drop;
                h.ph = wrap1(h.ph + h.f * self.inv_sr);
                let mut y = sin01(h.ph) * h.amp;
                h.amp *= h.dec;
                h.lp += lp_a * (self.hit_noise.bi() - h.lp);
                y += h.lp * h.noise * 3.0;
                h.noise *= h.ndec;
                let y = soft(y);
                self.far[0][pos + i] += y * pl * 2.0;
                self.far[1][pos + i] += y * pr * 2.0;
                sq[4] += y * y;
            }
        }
        for k in 0..5 {
            self.life.sq[k] += sq[k];
        }
    }

    /// Render a block: notes at their sample, layers, filter, effects.
    pub fn process(
        &mut self,
        values: &[f32],
        t: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        let fx = fx_params(values);
        let space = values[SPACE] * 0.01;
        let width = values[WIDTH] * 0.01;
        let out = db_to_gain(values[OUTPUT] + OUT_TRIM_DB);
        let dry = 1.0 - 0.35 * space;
        let far_dry = 0.3 + 0.7 * (1.0 - space);
        let seed = values[SEED].round() as u32 + 1;
        self.want_seed = seed;
        if seed != self.seed {
            self.reseed(seed);
        }
        let mut ni = 0;
        let mut start = 0;
        while start < n {
            let max = (n - start).min(MAX_SLICE);
            let mut len = max;
            for b in self.far.iter_mut() {
                b[..max].fill(0.0);
            }
            let (sl, sr) = (&mut l[start..start + max], &mut r[start..start + max]);
            sl.fill(0.0);
            sr.fill(0.0);
            let mut pos = 0;
            while pos < len {
                // A note out of silence starts a new slice, so the effects
                // restart exactly on its sample.
                if pos > 0
                    && notes.get(ni).is_some_and(|x| {
                        x.offset as usize <= start + pos && matches!(x.kind, NoteKind::On { .. })
                    })
                    && self.idle()
                {
                    len = pos;
                    break;
                }
                while ni < notes.len() && (notes[ni].offset as usize) <= start + pos {
                    self.note(&notes[ni]);
                    ni += 1;
                }
                if self.ctl_left == 0 {
                    self.control(values, t, start + pos);
                    self.ctl_left = CTL;
                }
                let next = notes
                    .get(ni)
                    .map(|x| (x.offset as usize).saturating_sub(start))
                    .unwrap_or(len)
                    .min(len);
                let seg = (self.ctl_left as usize)
                    .min(len - pos)
                    .min(next.saturating_sub(pos).max(1));
                self.render(pos, seg, sl, sr);
                pos += seg;
                self.ctl_left -= seg as u32;
                self.counter += seg as u64;
            }
            let (sl, sr) = (&mut sl[..len], &mut sr[..len]);
            let [fl, fr] = &self.far;
            if let Some(f) = self.fx.as_mut() {
                f.process(
                    &fx,
                    width,
                    dry,
                    out,
                    (&fl[..len], &fr[..len]),
                    far_dry,
                    sl,
                    sr,
                );
            } else {
                for i in 0..len {
                    sl[i] = (sl[i] + 0.5 * fl[i]) * out;
                    sr[i] = (sr[i] + 0.5 * fr[i]) * out;
                }
            }
            for (a, b) in sl.iter_mut().zip(sr.iter_mut()) {
                *a = ceiling(if a.is_finite() { *a } else { 0.0 }, 0.98, 0.85);
                *b = ceiling(if b.is_finite() { *b } else { 0.0 }, 0.98, 0.85);
            }
            start += len;
        }
        // Notes past the end of the block (should not happen): apply.
        while ni < notes.len() {
            self.note(&notes[ni]);
            ni += 1;
        }
        // Layer meters for the display: a smoothed RMS per layer.
        let k = 1.0 - (-(n as f32) / (0.25 * self.sr)).exp();
        for c in 0..5 {
            let ms = self.life.sq[c] / n.max(1) as f32;
            let cur = self.life.layers[c];
            self.life.layers[c] = (cur * cur + (ms - cur * cur) * k).max(0.0).sqrt();
            self.life.sq[c] = 0.0;
        }
    }
}

/// The global values a voice reads at a control update.
struct GlobalCtl {
    fr: Frame,
    bend: f32,
    bright: f32,
    tide: f32,
    swell: f32,
    layer: [f32; 4],
    f1: f32,
    f2: f32,
    rust: [f32; NM],
    lowest: Option<u8>,
    dt: f32,
    sr: f32,
}

#[inline]
fn bump(f: f32, centre: f32, width: f32) -> f32 {
    let d = (f / centre).log2() / width;
    (-0.5 * d * d).exp()
}

impl Voice {
    /// Advance the envelope one control period and set every target.
    fn control(&mut self, g: &GlobalCtl) {
        let fr = &g.fr;
        let sr = g.sr;
        let ctl = CTL as f32;
        // ---- envelope
        if self.gate {
            self.att_x = (self.att_x + ctl / (fr.attack_s.max(0.005) * sr)).min(1.0);
            let x = self.att_x;
            self.gain = x * x * (3.0 - 2.0 * x);
        } else {
            let t = if self.stolen {
                0.05
            } else {
                fr.release_s.max(0.02)
            };
            self.gain *= 10f32.powf(-3.0 * ctl / (t * sr));
        }
        let env = if self.quiet() { 0.0 } else { self.gain };
        let vel = 0.55 + 0.45 * self.vel;
        let e = fr.evo;
        let m = fr.motion;
        let rng = &mut self.rng;
        let dt = g.dt;
        self.f0 = note_hz(self.key as f32 + fr.octave + g.bend);
        let f0 = self.f0;

        // ---- overtones
        let sp = &SPECTRA_TABLE[fr.spectrum];
        let slope =
            (0.35 + 1.6 * fr.dark - 0.5 * g.swell - 0.3 * g.tide + 0.25 * g.bright * e).max(0.1);
        let count = 2.0 + fr.density * 14.0;
        let depth = 0.08 + 0.92 * e;
        let breath_p = 26.0 - 23.0 * e;
        let choir = fr.spectrum == CHOIR;
        let mut weights = [0.0f32; NP];
        let mut norm = 0.0f32;
        for k in 0..NP {
            let ratio = sp.ratio[k];
            let f = f0 * ratio;
            let nyq = ((0.42 * sr - f) / (0.07 * sr)).clamp(0.0, 1.0);
            let dens = (count - k as f32).clamp(0.0, 1.0);
            let mut w = sp.weight[k] * (-slope * ratio.ln()).exp() * nyq * dens;
            if choir {
                w *= 0.12
                    + bump(f, g.f1, 0.35)
                    + 0.7 * bump(f, g.f2, 0.3)
                    + 0.25 * bump(f, 2800.0, 0.25);
            }
            weights[k] = w;
            norm += w * w;
        }
        let norm = if norm > 1e-12 { 1.0 / norm.sqrt() } else { 0.0 };
        let level = fr.harm * g.layer[0] * HARM_GAIN * env * vel * (1.0 + 0.12 * g.tide);
        for k in 0..NP {
            let b = self.breath[k].step(rng, dt, breath_p * (0.7 + 0.04 * k as f32));
            let breath = (1.0 + depth * 0.95 * (2.0 * b - 1.0)).max(0.0);
            let target = weights[k] * norm * level * breath;
            if target == 0.0 && self.amp[k].abs() < 1e-7 {
                self.amp[k] = 0.0;
            }
            self.damp[k] = (target - self.amp[k]) / ctl;
            let d = self.drift[k].step(rng, dt, 9.0 - 5.0 * m);
            let cents = sp.cents[k] + m * 9.0 * (2.0 * d - 1.0);
            let fa = f0 * sp.ratio[k] * (cents * (1.0 / 1200.0)).exp2();
            let bw = self.beat[k].step(rng, dt, 7.0);
            let beat = m * (0.06 + 0.6 * bw) * (1.0 + 0.08 * k as f32);
            self.freq[k] = fa;
            self.inc_a[k] = (fa / sr).min(0.49);
            self.inc_b[k] = ((fa + beat) / sr).min(0.49);
        }
        for c in 0..NP / 8 {
            self.lane_on[c] = (c * 8..c * 8 + 8).any(|k| self.amp[k] != 0.0 || self.damp[k] != 0.0);
        }

        // ---- sub: only under the lowest note
        let is_low = g.lowest == Some(self.key);
        let k_sub = 1.0 - (-dt / 1.2).exp();
        self.sub_w += ((if is_low { 1.0 } else { 0.0 }) - self.sub_w) * k_sub;
        let sb = 0.5 + (self.sub_walk.step(rng, dt, 12.0 - 6.0 * e) - 0.5) * depth;
        self.sub_freq = f0 * fr.sub_ratio;
        self.sub_inc = (self.sub_freq / sr).min(0.49);
        let sub_t = fr.sub
            * g.layer[1]
            * SUB_GAIN
            * env
            * vel
            * self.sub_w
            * (0.75 + 0.25 * sb)
            * if self.sub_freq < 18.0 { 0.0 } else { 1.0 };
        self.sub_d = (sub_t - self.sub_amp) / ctl;

        // ---- air tuned to the note
        let hmax = 2.0 + 6.0 * fr.density;
        let q = 0.5 - 0.46 * fr.tune;
        let gust = 0.5 + (self.air_walk[2].step(rng, dt, 4.0 - 2.0 * e) - 0.5) * depth;
        let air_level = fr.air
            * fr.tune
            * g.layer[2]
            * AIR_GAIN
            * env
            * vel
            * (0.35 + 0.65 * gust)
            * (1.0 + 0.6 * g.swell);
        for c in 0..2 {
            let w = 0.5 + (self.air_walk[c].step(rng, dt, 10.0 - 6.0 * e) - 0.5) * depth;
            // A wandering harmonic (whole numbers pull it in tune).
            let h = 1.0 + w * (hmax - 1.0);
            let h = h + (h.round() - h) * fr.tune * 0.8;
            let fc = (f0 * h).min(0.4 * sr);
            self.air_c[c] = svf_coefs(sr, fc, q);
            let norm = (q * sr / (std::f32::consts::PI * fc)).sqrt() * 1.732;
            let target = air_level * norm * (fc / 2000.0).max(1.0).powf(-fr.dark);
            if target == 0.0 && self.air_amp[c].abs() < 1e-7 {
                self.air_amp[c] = 0.0;
            }
            self.air_d[c] = (target - self.air_amp[c]) / ctl;
        }
        self.air_on = self.air_amp != [0.0; 2] || self.air_d != [0.0; 2];

        // ---- metal
        let kind = fr.metal_kind;
        let base = f0 * 2.0;
        let key = (base, kind, if kind == 3 { g.rust[0].to_bits() } else { 0 });
        let nm = (2.0 + fr.density * 4.0).round() as usize;
        self.nmodes = nm.min(NM);
        if self.tuned != key {
            self.tuned = key;
            let ring = METAL_RING[kind];
            for i in 0..NM {
                let ratio = if kind < 3 {
                    METAL_RATIOS[kind][i]
                } else {
                    g.rust[i]
                };
                let f = base * ratio;
                self.mode_freq[i] = f;
                let t60 = ring / ratio.max(0.5).sqrt();
                self.modes[i].tune(sr, f.min(0.42 * sr), t60);
            }
        }
        let mut msum = 0.0f32;
        for i in 0..NM {
            let w = 0.5 + (self.mode_walk[i].step(rng, dt, 14.0 - 9.0 * e) - 0.5) * depth;
            let on = if i < self.nmodes && self.mode_freq[i] < 0.4 * sr {
                1.0
            } else {
                0.0
            };
            let tilt = (self.mode_freq[i] / base).max(0.5).powf(-0.8 * fr.dark);
            let v = on * tilt * (0.1 + 0.9 * w * w);
            self.mode_w[i] = v;
            msum += v * v;
        }
        let mnorm = if msum > 1e-12 { 1.0 / msum.sqrt() } else { 0.0 };
        for w in self.mode_w.iter_mut() {
            *w *= mnorm;
        }
        let pressure = 0.5 + (self.bow_walk.step(rng, dt, 8.0 - 5.0 * e) - 0.5) * depth;
        let bow_t = fr.metal
            * g.layer[3]
            * (0.25 + 0.75 * pressure * pressure)
            * (1.0 + g.swell)
            * if self.gate || self.gain > 1e-3 {
                1.0
            } else {
                0.0
            };
        self.bow_d = (bow_t - self.bow) / ctl;
        let metal_t = METAL_GAIN * env.max(if self.stolen { 0.0 } else { 0.3 * env }) * vel;
        self.metal_d = (metal_t - self.metal_amp) / ctl;
        let ringing = self.modes.iter().any(|m| m.level() > 1e-5);
        self.metal_live = fr.metal > 0.0 || ringing || self.bow > 0.0;
    }

    /// Render into `l`, `r` (added), adding each layer's energy to `sq`.
    fn render(&mut self, l: &mut [f32], r: &mut [f32], sq: &mut [f32; 5]) {
        let n = l.len();
        for i in 0..n {
            // Eight independent lanes so the compiler can use SIMD (a
            // single running sum would force one partial at a time).
            let mut sa = [0.0f32; 8];
            let mut sb = [0.0f32; 8];
            // The lower eight partials beat against a twin; the upper
            // eight (quieter, and beating fast anyway) are single.
            if self.lane_on[0] {
                for j in 0..8 {
                    let pa = self.ph_a[j] + self.inc_a[j];
                    let pa = pa - (pa as i32) as f32;
                    let pb = self.ph_b[j] + self.inc_b[j];
                    let pb = pb - (pb as i32) as f32;
                    self.ph_a[j] = pa;
                    self.ph_b[j] = pb;
                    let amp = self.amp[j] + self.damp[j];
                    self.amp[j] = amp;
                    sa[j] += amp * sin01(pa);
                    sb[j] += amp * sin01(pb);
                }
            }
            if self.lane_on[1] {
                for j in 0..8 {
                    let k = 8 + j;
                    let pa = self.ph_a[k] + self.inc_a[k];
                    let pa = pa - (pa as i32) as f32;
                    self.ph_a[k] = pa;
                    let amp = self.amp[k] + self.damp[k];
                    self.amp[k] = amp;
                    let y = amp * sin01(pa);
                    sa[j] += y;
                    sb[j] += y;
                }
            }
            let a = (sa[0] + sa[4]) + (sa[1] + sa[5]) + (sa[2] + sa[6]) + (sa[3] + sa[7]);
            let b = (sb[0] + sb[4]) + (sb[1] + sb[5]) + (sb[2] + sb[6]) + (sb[3] + sb[7]);
            sq[0] += 0.5 * (a * a + b * b);
            // Sub with a touch of second harmonic so it speaks on small
            // speakers.
            self.sub_ph = wrap1(self.sub_ph + self.sub_inc);
            self.sub_amp += self.sub_d;
            let s1 = sin01(self.sub_ph);
            let s = self.sub_amp * (s1 + 0.12 * sin01(fract(2.0 * self.sub_ph)));
            sq[1] += s * s;
            // Air.
            let (mut al, mut ar) = (0.0, 0.0);
            if self.air_on {
                self.air_amp[0] += self.air_d[0];
                self.air_amp[1] += self.air_d[1];
                let x0 = self.rng.bi();
                let x1 = self.rng.bi();
                al = self.air[0].tick(x0, &self.air_c[0]).1 * self.air_amp[0];
                ar = self.air[1].tick(x1, &self.air_c[1]).1 * self.air_amp[1];
                sq[2] += 0.5 * (al * al + ar * ar);
            }
            // The two beating copies lean left and right but share a
            // little of each other, so the stereo stays solid in mono.
            l[i] += a + BLEND * b + s + al + BLEND * ar;
            r[i] += b + BLEND * a + s + ar + BLEND * al;
        }
        if self.metal_live {
            for i in 0..n {
                self.bow += self.bow_d;
                self.metal_amp += self.metal_d;
                let x = self.bow_rng.bi() * self.bow;
                let (mut ml, mut mr) = (0.0f32, 0.0f32);
                for k in 0..NM {
                    let y = self.modes[k].tick(x * self.mode_w[k]);
                    ml += y * (1.0 - MODE_PAN[k]);
                    mr += y * (1.0 + MODE_PAN[k]);
                }
                let (ml, mr) = (ml * self.metal_amp, mr * self.metal_amp);
                sq[3] += 0.5 * (ml * ml + mr * mr);
                l[i] += ml;
                r[i] += mr;
            }
        } else {
            for _ in 0..n {
                self.bow += self.bow_d;
                self.metal_amp += self.metal_d;
            }
        }
    }
}

/// The effect settings from the parameter values.
pub fn fx_params(v: &[f32]) -> FxParams {
    let age = v[AGE] * 0.01;
    FxParams {
        tape_drive: v[DRIVE] * 0.01,
        tape_mix: 1.0,
        tape_age: age,
        tape_wow: age * 0.8,
        rv_size: v[SIZE] * 0.01,
        rv_decay_s: v[DECAY] * 0.001,
        rv_tone: 0.45 - 0.35 * v[DARKNESS] * 0.01,
        rv_mix: v[SPACE] * 0.01,
    }
}

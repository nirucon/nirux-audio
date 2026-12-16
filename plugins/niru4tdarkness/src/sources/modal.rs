//! The modal engine: Bowed Metal and Upright Bass.
//!
//! Every voice is a bank of up to `MODES` resonant modes, each a decaying
//! complex rotation (as in NIRUKEYS' modal bank: four multiplies a
//! sample, laid out so the compiler vectorises them) that is driven by an
//! excitation instead of only ringing out:
//!
//! - a strike or a pluck puts energy straight into the modes (a mallet or
//!   a finger: harder is brighter and louder);
//! - a bow feeds them filtered noise that grains like stick and slip,
//!   with a bow-pressure envelope that swells (the bass's arco adds a
//!   band-limited pulse at its pitch, so the string speaks);
//! - a scrape feeds sparse rough impulses.
//!
//! The objects are original mode sets: a thin plate for the cymbal and
//! the struck plate, a gong whose modes slide after the hit, a dense
//! sheet, and four water rods that wobble slowly; the bass is a string
//! with a little stiffness, a pluck position and a wooden body. Darkness
//! takes the highs away, Motion lets the modes beat and drift, Length
//! scales every decay (a gong rings close to a minute at the top),
//! Texture changes bow pressure and roughness. The top is always tamed:
//! nothing above about 9 kHz, gentle above 3.
#![allow(clippy::needless_range_loop)]
use super::Play;
use crate::params::{SRC_BASS, SRC_METAL};
use std::f32::consts::TAU;

/// Modes per voice.
pub const MODES: usize = 32;
/// Voices a track may ask for, and spares for the ones fading out.
const MAXV: usize = 16;
const SLOTS: usize = MAXV + 4;
/// Fade of a stolen voice (seconds).
const STEAL_S: f32 = 0.008;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shape {
    Plate,
    Gong,
    Sheet,
    Rods,
    String,
}

/// How a variant is made.
#[derive(Clone, Copy, Debug)]
struct Obj {
    shape: Shape,
    /// Decay of the lowest mode at Length 50 % (seconds).
    t60: f32,
    /// Extra damping per kHz (higher modes die sooner).
    hi_damp: f32,
    /// Strike or pluck energy at note on (0: none).
    strike: f32,
    /// Bowed noise level while held.
    bow: f32,
    /// Bowed pulse at the pitch (the bass's arco).
    saw: f32,
    /// Scrape impulses per second at Texture 50 %.
    scrape: f32,
    /// Where a string is plucked (0..0.5) or the mallet's hardness.
    pos: f32,
    /// The brightest the object gets (Hz, at Darkness 0).
    bright: f32,
    /// Modes slide after the hit (gong), and wobble (water rods).
    slide: f32,
    wobble: f32,
    /// Level trim so the twelve sit near each other.
    gain: f32,
}

const METAL: [Obj; 6] = [
    // Bowed Cymbal: a thin plate, many close modes, a long bowed swell.
    Obj {
        shape: Shape::Plate,
        t60: 9.0,
        hi_damp: 0.35,
        strike: 0.0,
        bow: 1.0,
        saw: 0.0,
        scrape: 0.0,
        pos: 0.0,
        bright: 5200.0,
        slide: 0.0,
        wobble: 0.0,
        gain: 0.78,
    },
    // Bowed Gong: low, heavy and slow to speak.
    Obj {
        shape: Shape::Gong,
        t60: 16.0,
        hi_damp: 0.5,
        strike: 0.0,
        bow: 1.0,
        saw: 0.0,
        scrape: 0.0,
        pos: 0.0,
        bright: 3200.0,
        slide: 0.4,
        wobble: 0.0,
        gain: 1.33,
    },
    // Scraped Sheet: a dense sheet under a rough scrape.
    Obj {
        shape: Shape::Sheet,
        t60: 4.0,
        hi_damp: 0.6,
        strike: 0.0,
        bow: 0.35,
        saw: 0.0,
        scrape: 90.0,
        pos: 0.0,
        bright: 4200.0,
        slide: 0.0,
        wobble: 0.0,
        gain: 0.25,
    },
    // Water Rods: four rods of different lengths, wobbling slowly.
    Obj {
        shape: Shape::Rods,
        t60: 7.0,
        hi_damp: 0.4,
        strike: 0.0,
        bow: 1.0,
        saw: 0.0,
        scrape: 0.0,
        pos: 0.0,
        bright: 4500.0,
        slide: 0.0,
        wobble: 1.0,
        gain: 0.9,
    },
    // Struck Plate: a soft mallet on a plate.
    Obj {
        shape: Shape::Plate,
        t60: 7.0,
        hi_damp: 0.45,
        strike: 1.0,
        bow: 0.0,
        saw: 0.0,
        scrape: 0.0,
        pos: 0.45,
        bright: 4200.0,
        slide: 0.0,
        wobble: 0.0,
        gain: 0.75,
    },
    // Struck Gong: a felt beater, the modes sliding down after it.
    Obj {
        shape: Shape::Gong,
        t60: 18.0,
        hi_damp: 0.4,
        strike: 1.0,
        bow: 0.0,
        saw: 0.0,
        scrape: 0.0,
        pos: 0.35,
        bright: 3000.0,
        slide: 1.0,
        wobble: 0.0,
        gain: 0.45,
    },
];

const BASS: [Obj; 6] = [
    // Pizzicato: plucked near the end of the fingerboard.
    Obj {
        shape: Shape::String,
        t60: 3.2,
        hi_damp: 1.6,
        strike: 1.0,
        bow: 0.0,
        saw: 0.0,
        scrape: 0.0,
        pos: 0.22,
        bright: 2600.0,
        slide: 0.0,
        wobble: 0.0,
        gain: 1.1,
    },
    // Fingered: rounder, plucked further in, a little shorter.
    Obj {
        shape: Shape::String,
        t60: 2.4,
        hi_damp: 2.2,
        strike: 1.0,
        bow: 0.0,
        saw: 0.0,
        scrape: 0.0,
        pos: 0.32,
        bright: 1900.0,
        slide: 0.0,
        wobble: 0.0,
        gain: 1.2,
    },
    // Arco: bowed, sustained while held.
    Obj {
        shape: Shape::String,
        t60: 2.0,
        hi_damp: 1.2,
        strike: 0.0,
        bow: 0.35,
        saw: 1.0,
        scrape: 0.0,
        pos: 0.12,
        bright: 2400.0,
        slide: 0.0,
        wobble: 0.0,
        gain: 1.0,
    },
    // Muted: the palm on the strings, a short thump.
    Obj {
        shape: Shape::String,
        t60: 0.45,
        hi_damp: 3.5,
        strike: 1.0,
        bow: 0.0,
        saw: 0.0,
        scrape: 0.0,
        pos: 0.27,
        bright: 1400.0,
        slide: 0.0,
        wobble: 0.0,
        gain: 2.4,
    },
    // Night Walk: a walking pizzicato, a touch brighter and quicker.
    Obj {
        shape: Shape::String,
        t60: 1.6,
        hi_damp: 1.8,
        strike: 1.0,
        bow: 0.0,
        saw: 0.0,
        scrape: 0.0,
        pos: 0.18,
        bright: 3000.0,
        slide: 0.0,
        wobble: 0.0,
        gain: 1.3,
    },
    // Deep Arco: a slow, dark bow.
    Obj {
        shape: Shape::String,
        t60: 2.6,
        hi_damp: 1.8,
        strike: 0.0,
        bow: 0.5,
        saw: 0.8,
        scrape: 0.0,
        pos: 0.1,
        bright: 1500.0,
        slide: 0.0,
        wobble: 0.0,
        gain: 1.05,
    },
];

fn obj(source: usize, variant: usize) -> Obj {
    let v = variant.min(5);
    if source == SRC_BASS {
        BASS[v]
    } else {
        METAL[v]
    }
}

/// A small, fast random source.
#[derive(Clone, Copy)]
struct Rng(u32);
impl Rng {
    #[inline]
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 * (1.0 / 16_777_216.0)
    }
    #[inline]
    fn bi(&mut self) -> f32 {
        self.next() * 2.0 - 1.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Off,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Copy)]
#[repr(C, align(32))]
struct Voice {
    re: [f32; MODES],
    im: [f32; MODES],
    cr: [f32; MODES],
    ci: [f32; MODES],
    /// Input gains for noise and for the pulse, and the pan weights.
    gn: [f32; MODES],
    gs: [f32; MODES],
    wl: [f32; MODES],
    wr: [f32; MODES],
    /// Each mode's ratio to the fundamental, its slide and drift.
    ratio: [f32; MODES],
    slide: [f32; MODES],
    drift_rate: [f32; MODES],
    drift_ph: [f32; MODES],
    /// Each mode's pole radius (per sample).
    rad: [f32; MODES],
    /// Mode amplitudes for strikes and scrapes.
    amp: [f32; MODES],
    n: usize,
    obj: Obj,
    source: usize,
    variant: usize,
    key: u8,
    vel: f32,
    gated: bool,
    stage: Stage,
    /// Bow pressure envelope (0..1) and the output's attack ramp.
    env: f32,
    swell: f32,
    /// Release fade of the output and a steal fade.
    fade: f32,
    steal: f32,
    /// Pitch: the note now and where it glides to (semitones, MIDI).
    pitch: f32,
    target: f32,
    /// Seconds since the note started (slides, wobble).
    age: f32,
    /// The pulse's phase, the bow grain and the noise filters.
    ph: f32,
    grain: f32,
    lp1: f32,
    lp2: f32,
    rng: Rng,
    order: u32,
    /// Peak of the last chunk (for idle and stealing).
    peak: f32,
}

impl Voice {
    fn empty() -> Self {
        Voice {
            re: [0.0; MODES],
            im: [0.0; MODES],
            cr: [0.0; MODES],
            ci: [0.0; MODES],
            gn: [0.0; MODES],
            gs: [0.0; MODES],
            wl: [0.0; MODES],
            wr: [0.0; MODES],
            ratio: [0.0; MODES],
            slide: [0.0; MODES],
            drift_rate: [0.0; MODES],
            drift_ph: [0.0; MODES],
            rad: [0.0; MODES],
            amp: [0.0; MODES],
            n: 0,
            obj: METAL[0],
            source: SRC_METAL,
            variant: 0,
            key: 0,
            vel: 0.0,
            gated: false,
            stage: Stage::Off,
            env: 0.0,
            swell: 0.0,
            fade: 1.0,
            steal: 1.0,
            pitch: 60.0,
            target: 60.0,
            age: 0.0,
            ph: 0.0,
            grain: 1.0,
            lp1: 0.0,
            lp2: 0.0,
            rng: Rng(1),
            order: 0,
            peak: 0.0,
        }
    }

    fn active(&self) -> bool {
        self.stage != Stage::Off
    }
}

pub struct Modal {
    sr: f32,
    v: Box<[Voice; SLOTS]>,
    order: u32,
    /// Keys held, newest last (mono returns to the one before).
    held: [u8; 16],
    nheld: usize,
}

/// The pitch of a key with the track's octave and tune (semitones).
fn note_pitch(p: &Play, key: u8) -> f32 {
    key as f32 + 12.0 * p.octave as f32 + p.tune * 0.01
}

impl Modal {
    pub fn new(sr: f32) -> Box<Self> {
        Box::new(Modal {
            sr: sr.max(8000.0),
            v: Box::new([Voice::empty(); SLOTS]),
            order: 0,
            held: [0; 16],
            nheld: 0,
        })
    }

    pub fn reset(&mut self) {
        for v in self.v.iter_mut() {
            *v = Voice::empty();
        }
        self.nheld = 0;
    }

    pub fn idle(&self) -> bool {
        self.v.iter().all(|v| !v.active())
    }

    /// The longest ring after the last note (seconds).
    pub fn tail_s(&self, p: &Play) -> f32 {
        let o = obj(p.source, p.variant);
        o.t60 * length_scale(p.length) * 1.1 + p.release.min(60.0)
    }

    fn push_held(&mut self, key: u8) {
        self.drop_held(key);
        if self.nheld == self.held.len() {
            self.held.copy_within(1.., 0);
            self.nheld -= 1;
        }
        self.held[self.nheld] = key;
        self.nheld += 1;
    }

    fn drop_held(&mut self, key: u8) {
        if let Some(i) = self.held[..self.nheld].iter().position(|&k| k == key) {
            self.held.copy_within(i + 1..self.nheld, i);
            self.nheld -= 1;
        }
    }

    pub fn note_on(&mut self, p: &Play, key: u8, vel: f32) {
        self.push_held(key);
        let vel = (1.0 - p.velocity * (1.0 - vel.clamp(0.0, 1.0))).clamp(0.05, 1.0);
        let poly = p.poly.clamp(1, MAXV);
        let target = note_pitch(p, key);
        // Mono: a held voice slides to the new key.
        if poly == 1 {
            if let Some(v) = self
                .v
                .iter_mut()
                .find(|v| v.active() && v.gated && v.steal >= 1.0)
            {
                if v.source == p.source && v.variant == p.variant {
                    v.key = key;
                    v.target = target;
                    if p.glide <= 0.0 {
                        v.pitch = target;
                    }
                    // A pluck speaks again unless legato.
                    if v.obj.strike > 0.0 && !p.legato {
                        strike(v, vel, p);
                    }
                    return;
                }
            }
        }
        // Voices sounding beyond the polyphony are faded out.
        let mut sounding = self
            .v
            .iter()
            .filter(|v| v.active() && v.steal >= 1.0)
            .count();
        while sounding >= poly {
            let victim = self
                .v
                .iter()
                .enumerate()
                .filter(|(_, v)| v.active() && v.steal >= 1.0)
                .min_by(|a, b| {
                    // Released voices first, then the quietest, then the oldest.
                    let ka = (a.1.gated as u8, a.1.peak, a.1.order);
                    let kb = (b.1.gated as u8, b.1.peak, b.1.order);
                    ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i);
            match victim {
                Some(i) => self.v[i].steal = 0.999,
                None => break,
            }
            sounding -= 1;
        }
        let slot = match self.v.iter().position(|v| !v.active()) {
            Some(i) => i,
            None => {
                // Every slot busy: take the fade that is furthest along.
                let i = self
                    .v
                    .iter()
                    .enumerate()
                    .min_by(|a, b| {
                        a.1.steal
                            .partial_cmp(&b.1.steal)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                i
            }
        };
        self.order = self.order.wrapping_add(1);
        let sr = self.sr;
        let v = &mut self.v[slot];
        start(v, sr, p, key, target, vel, self.order);
    }

    pub fn note_off(&mut self, p: &Play, key: u8) {
        self.drop_held(key);
        let poly = p.poly.clamp(1, MAXV);
        for v in self.v.iter_mut() {
            if v.active() && v.gated && v.key == key && v.steal >= 1.0 {
                if poly == 1 && self.nheld > 0 {
                    // Back to the key still held.
                    let k = self.held[self.nheld - 1];
                    v.key = k;
                    v.target = note_pitch(p, k);
                    if p.glide <= 0.0 {
                        v.pitch = v.target;
                    }
                } else {
                    v.gated = false;
                    v.stage = Stage::Release;
                }
            }
        }
    }

    pub fn notes_off(&mut self) {
        self.nheld = 0;
        for v in self.v.iter_mut() {
            if v.active() {
                v.gated = false;
                v.stage = Stage::Release;
            }
        }
    }

    pub fn kill(&mut self) {
        self.reset();
    }

    /// Adds into `l`/`r` (at most 64 samples).
    pub fn render(&mut self, p: &Play, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        if n == 0 {
            return;
        }
        let sr = self.sr;
        let dt = n as f32 / sr;
        for v in self.v.iter_mut().filter(|v| v.active()) {
            render_voice(v, p, sr, dt, &mut l[..n], &mut r[..n]);
        }
    }
}

/// Length 0..1 as a factor on every decay (0.25x to 4x).
fn length_scale(length: f32) -> f32 {
    4f32.powf(2.0 * length.clamp(0.0, 1.0) - 1.0)
}

/// Lay out the modes of a new note.
fn start(v: &mut Voice, sr: f32, p: &Play, key: u8, target: f32, vel: f32, order: u32) {
    let o = obj(p.source, p.variant);
    let seed = p
        .seed
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add((p.variant as u32 + 1) * 7919 + (p.source as u32) * 104_729)
        | 1;
    let mut rng = Rng(seed);
    let note_rng = Rng(seed ^ (key as u32).wrapping_mul(0x85eb_ca6b) ^ order | 1);
    *v = Voice::empty();
    v.obj = o;
    v.source = p.source;
    v.variant = p.variant;
    v.key = key;
    v.vel = vel;
    v.gated = true;
    v.stage = Stage::Attack;
    v.pitch = target;
    v.target = target;
    v.order = order;
    v.rng = Rng(note_rng.0 ^ 0x2545_f491 | 1);
    v.swell = if p.attack <= 0.002 { 1.0 } else { 0.0 };
    v.peak = 1.0;

    let f0 = 440.0 * 2f32.powf((target - 69.0) / 12.0);
    let top = (0.42 * sr).min(9000.0);
    // Ratios and raw amplitudes by shape.
    let mut ratios = [0.0f32; MODES];
    let mut amps = [0.0f32; MODES];
    match o.shape {
        Shape::Plate => {
            for k in 0..MODES {
                let x = k as f32 + 0.62;
                ratios[k] = (x / 0.62).powf(1.38) * (1.0 + 0.03 * rng.bi());
                amps[k] = 1.0 / (1.0 + 0.12 * k as f32) * (0.6 + 0.4 * rng.next());
            }
            // Keep the first mode the fundamental.
            ratios[0] = 1.0;
        }
        Shape::Gong => {
            // A low cluster near harmonic, then a widening spread.
            const LOW: [f32; 8] = [1.0, 1.51, 2.02, 2.47, 2.99, 3.38, 4.04, 4.61];
            for k in 0..MODES {
                ratios[k] = if k < LOW.len() {
                    LOW[k] * (1.0 + 0.008 * rng.bi())
                } else {
                    4.61 * (1.0 + (k - 7) as f32 * 0.19).powf(1.25) * (1.0 + 0.04 * rng.bi())
                };
                amps[k] = 1.0 / (1.0 + 0.16 * k as f32) * (0.5 + 0.5 * rng.next());
                v.slide[k] = o.slide
                    * if k < 4 {
                        -0.012
                    } else {
                        0.006 * rng.bi() - 0.004
                    };
            }
        }
        Shape::Sheet => {
            for k in 0..MODES {
                ratios[k] = 1.0 + 0.33 * (k as f32).powf(1.17) * (1.0 + 0.06 * rng.bi());
                amps[k] = 1.0 / (1.0 + 0.05 * k as f32) * (0.4 + 0.6 * rng.next());
            }
        }
        Shape::Rods => {
            // Four rods (a dark chord), each a free bar: 1, 2.76, 5.40, 8.93.
            const RODS: [f32; 4] = [1.0, 1.189, 1.498, 1.682];
            const BAR: [f32; 8] = [1.0, 2.756, 5.404, 8.933, 13.34, 18.64, 24.8, 31.9];
            for k in 0..MODES {
                let rod = k % 4;
                let m = k / 4;
                ratios[k] = RODS[rod] * BAR[m] * (1.0 + 0.004 * rng.bi());
                amps[k] = (1.0 / (1.0 + 0.9 * m as f32)) * (0.7 + 0.3 * rng.next());
            }
        }
        Shape::String => {
            let b = 0.00018;
            for k in 0..MODES {
                let h = (k + 1) as f32;
                ratios[k] = h * (1.0 + b * h * h).sqrt();
                // Plucked at `pos`: sin(pi h pos) / h; arco: about 1/h.
                let pl = (std::f32::consts::PI * h * o.pos).sin().abs() / h;
                amps[k] = if o.strike > 0.0 { pl } else { 1.0 / h };
            }
        }
    }
    // Brightness: the object's, less with Darkness, more with velocity on
    // strikes; a gentle extra fall above 3 kHz.
    let bright = o.bright * (1.0 - 0.72 * p.darkness) * (0.55 + 0.6 * vel);
    let lscale = length_scale(p.length);
    let mut m = 0;
    let mut energy = 0.0f32;
    // A string needs fewer modes than a plate.
    let limit = if o.shape == Shape::String { 24 } else { MODES };
    for k in 0..MODES {
        let f = f0 * ratios[k];
        if m == limit {
            break;
        }
        if !(20.0..top).contains(&f) {
            continue;
        }
        let tilt = (-f / bright.max(200.0)).exp() / (1.0 + (f / 3000.0).powi(2));
        let mut a = amps[k] * tilt;
        if o.shape == Shape::String {
            // A wooden body: a lift near 110 and 220 Hz, a soft low end.
            let body = 1.0 + 0.6 * bump(f, 110.0, 0.5) + 0.4 * bump(f, 220.0, 0.4);
            a *= body * (f / (f + 45.0));
        }
        let t60 = (o.t60 * lscale / (1.0 + o.hi_damp * f / 1000.0)).max(0.04);
        let t60 = if o.shape == Shape::String {
            t60 / (1.0 + 0.06 * k as f32)
        } else {
            t60
        };
        v.ratio[m] = ratios[k];
        v.slide[m] = v.slide[k];
        v.rad[m] = (-6.9078 / (t60 * sr)).exp();
        v.amp[m] = a;
        v.drift_rate[m] = 0.05 + 0.35 * rng.next();
        v.drift_ph[m] = rng.next();
        let pan = if o.shape == Shape::String {
            0.5 + 0.12 * rng.bi()
        } else {
            0.5 + 0.38 * rng.bi()
        };
        let ang = pan * std::f32::consts::FRAC_PI_2;
        v.wl[m] = ang.cos() * std::f32::consts::SQRT_2;
        v.wr[m] = ang.sin() * std::f32::consts::SQRT_2;
        energy += a * a;
        m += 1;
    }
    v.n = m;
    let norm = if energy > 0.0 {
        1.0 / energy.sqrt()
    } else {
        0.0
    };
    for k in 0..m {
        v.amp[k] *= norm;
        let r = v.rad[k];
        // Noise drive: steady amplitude independent of the decay; the
        // pulse drives a mode at its own pitch, so (1 - r) keeps it level.
        v.gn[k] = v.amp[k] * (1.0 - r * r).sqrt();
        v.gs[k] = v.amp[k] * (1.0 - r);
    }
    update_coefs(v, p, sr);
    if o.strike > 0.0 {
        strike(v, vel, p);
    }
}

#[inline]
fn bump(f: f32, c: f32, width_oct: f32) -> f32 {
    let x = (f / c).log2() / width_oct;
    (-x * x).exp()
}

/// A mallet or a finger: energy straight into the modes, harder is
/// brighter.
fn strike(v: &mut Voice, vel: f32, p: &Play) {
    let o = v.obj;
    let f0 = 440.0 * 2f32.powf((v.pitch - 69.0) / 12.0);
    // A soft mallet (or finger) is a low-pass on the strike.
    let hard = (0.25 + 0.75 * vel) * (1.0 - 0.5 * p.darkness) * (0.6 + o.pos);
    let corner = 600.0 + 5000.0 * hard * hard;
    for k in 0..v.n {
        let f = f0 * v.ratio[k];
        let h = 1.0 / (1.0 + (f / corner).powi(2));
        let a = v.amp[k] * h * o.strike * vel * 0.55;
        // Put the energy in phase with the mode's rotation.
        v.re[k] += a;
    }
    v.peak = v.peak.max(vel);
}

/// The rotations for the current pitch, slides and drift.
fn update_coefs(v: &mut Voice, p: &Play, sr: f32) {
    let o = v.obj;
    let f0 = 440.0 * 2f32.powf((v.pitch + p.bend - 69.0) / 12.0);
    let slide_env = (-v.age / 1.8).exp();
    let drift = 0.0035 * p.motion;
    let wob = o.wobble * (0.006 + 0.03 * p.motion) * (TAU * 0.37 * v.age).sin()
        + o.wobble * 0.004 * (TAU * 0.11 * v.age + 1.3).sin();
    let nyq = 0.45 * sr;
    for k in 0..v.n {
        let d = drift * (TAU * (v.drift_ph[k] + v.drift_rate[k] * v.age)).sin();
        let f = (f0 * v.ratio[k] * (1.0 + v.slide[k] * slide_env + d + wob)).min(nyq);
        let w = TAU * f / sr;
        let (s, c) = w.sin_cos();
        v.cr[k] = v.rad[k] * c;
        v.ci[k] = v.rad[k] * s;
    }
}

fn render_voice(v: &mut Voice, p: &Play, sr: f32, dt: f32, l: &mut [f32], r: &mut [f32]) {
    let n = l.len();
    let o = v.obj;
    // Glide toward the target pitch.
    if v.pitch != v.target {
        if p.glide <= 0.0 {
            v.pitch = v.target;
        } else {
            let k = 1.0 - (-dt / (p.glide * 0.4)).exp();
            v.pitch += (v.target - v.pitch) * k;
            if (v.pitch - v.target).abs() < 0.002 {
                v.pitch = v.target;
            }
        }
    }
    v.age += dt;
    update_coefs(v, p, sr);

    // Envelope (per chunk, linear inside): the bow pressure.
    let e0 = v.env;
    match v.stage {
        Stage::Attack => {
            // Velocity bows faster.
            let att = (p.attack * (1.3 - 0.6 * v.vel)).max(0.002);
            v.env += dt / att;
            if v.env >= 1.0 {
                v.env = 1.0;
                v.stage = Stage::Decay;
            }
        }
        Stage::Decay => {
            let k = 1.0 - (-dt * 4.6 / p.decay.max(0.01)).exp();
            v.env += (p.sustain - v.env) * k;
            if (v.env - p.sustain).abs() < 1e-3 {
                v.env = p.sustain;
                v.stage = Stage::Sustain;
            }
        }
        Stage::Sustain => v.env = p.sustain,
        Stage::Release => {
            v.env *= (-dt * 9.0).exp();
        }
        Stage::Off => {}
    }
    let e1 = v.env;
    // The output's attack swell and its release fade.
    let s0 = v.swell;
    if v.swell < 1.0 {
        v.swell = (v.swell + dt / p.attack.max(0.002)).min(1.0);
    }
    let f0g = v.fade;
    if v.stage == Stage::Release {
        v.fade *= (-dt * 6.9078 / p.release.max(0.01)).exp();
    }
    let st0 = v.steal;
    if v.steal < 1.0 {
        v.steal = (v.steal - dt / STEAL_S).max(0.0);
    }
    let g0 = s0 * f0g * st0 * o.gain;
    let g1 = v.swell * v.fade * v.steal * o.gain;

    // Excitation settings.
    let tex = p.texture;
    let bow = o.bow * (0.55 + 0.9 * tex);
    let saw = o.saw;
    let f0 = 440.0 * 2f32.powf((v.pitch + p.bend - 69.0) / 12.0);
    let dph = (f0 / sr).min(0.45);
    // The bow noise: low-passed twice, darker with Darkness.
    let lpf = (1500.0 + 4000.0 * tex) * (1.0 - 0.6 * p.darkness);
    let lpk = 1.0 - (-TAU * lpf / sr).exp();
    // Stick and slip: the bow grabs and lets go (grains), rougher with Texture.
    let grain_rate = 18.0 + 60.0 * tex;
    let scrape_rate = o.scrape * (0.3 + 1.4 * tex) / sr;
    let continuous = (e0 > 1e-6 || e1 > 1e-6) && (bow > 0.0 || saw > 0.0);

    let inv = 1.0 / n as f32;
    let nm = v.n;
    let lanes = nm.div_ceil(8);
    let mut peak = 0.0f32;
    // The excitation state lives in registers for the chunk.
    let (mut rng, mut lp1, mut lp2, mut grain) = (v.rng, v.lp1, v.lp2, v.grain);
    let grain_p = grain_rate / sr;
    let bow_k = 0.25 * bow;
    let saw_k = 0.3 * saw;
    // The pulse: a rotating phasor (no sines per sample).
    let (mut ps, mut pc) = (TAU * v.ph).sin_cos();
    let (ds, dc) = (TAU * dph).sin_cos();
    for i in 0..n {
        let f = i as f32 * inv;
        let g = g0 + (g1 - g0) * f;
        let (mut en, mut es) = (0.0f32, 0.0f32);
        if continuous {
            let pres = e0 + (e1 - e0) * f;
            let x = rng.bi();
            lp1 += (x - lp1) * lpk;
            lp2 += (lp1 - lp2) * lpk;
            if rng.next() < grain_p {
                grain = 0.55 + 0.9 * rng.next();
            }
            en = lp2 * bow_k * pres * grain;
            if saw > 0.0 {
                let t = ps * dc + pc * ds;
                pc = pc * dc - ps * ds;
                ps = t;
                // A soft, band-limited slip shape: the pitch and its octave.
                let s = ps + 0.7 * ps * pc;
                es = s * saw_k * pres * (0.8 + 0.2 * grain);
            }
        }
        if scrape_rate > 0.0 && v.gated && rng.next() < scrape_rate * (0.2 + 0.8 * e1) {
            // A rough grain of the scrape: a random kick to every mode.
            let a = (0.15 + 0.25 * rng.next()) * v.vel;
            for k in 0..nm {
                v.re[k] += a * v.amp[k] * rng.bi();
            }
        }
        // Eight modes at a time, eight partial sums (so it vectorises).
        let mut al = [0.0f32; 8];
        let mut ar = [0.0f32; 8];
        for c in 0..lanes {
            let o8 = c * 8;
            let re: &mut [f32; 8] = (&mut v.re[o8..o8 + 8]).try_into().unwrap();
            let im: &mut [f32; 8] = (&mut v.im[o8..o8 + 8]).try_into().unwrap();
            let cr: &[f32; 8] = v.cr[o8..o8 + 8].try_into().unwrap();
            let ci: &[f32; 8] = v.ci[o8..o8 + 8].try_into().unwrap();
            let gn: &[f32; 8] = v.gn[o8..o8 + 8].try_into().unwrap();
            let gs: &[f32; 8] = v.gs[o8..o8 + 8].try_into().unwrap();
            let wl: &[f32; 8] = v.wl[o8..o8 + 8].try_into().unwrap();
            let wr: &[f32; 8] = v.wr[o8..o8 + 8].try_into().unwrap();
            for j in 0..8 {
                let a = re[j] * cr[j] - im[j] * ci[j] + gn[j] * en + gs[j] * es;
                let b = re[j] * ci[j] + im[j] * cr[j];
                re[j] = a;
                im[j] = b;
                al[j] += b * wl[j];
                ar[j] += b * wr[j];
            }
        }
        let sl = ((al[0] + al[4]) + (al[1] + al[5])) + ((al[2] + al[6]) + (al[3] + al[7]));
        let sr_ = ((ar[0] + ar[4]) + (ar[1] + ar[5])) + ((ar[2] + ar[6]) + (ar[3] + ar[7]));
        let (ol, or) = (soft(sl * g), soft(sr_ * g));
        peak = peak.max(ol.abs()).max(or.abs());
        l[i] += ol;
        r[i] += or;
    }
    v.rng = rng;
    v.lp1 = lp1;
    v.lp2 = lp2;
    v.grain = grain;
    v.ph = (v.ph + dph * n as f32).fract();
    // Denormals: clear what has died away.
    for k in 0..nm {
        if v.re[k].abs() < 1e-18 {
            v.re[k] = 0.0;
        }
        if v.im[k].abs() < 1e-18 {
            v.im[k] = 0.0;
        }
    }
    v.peak = peak;
    // Still being fed: a bow with pressure, or a held scrape.
    let fed = ((o.bow > 0.0 || o.saw > 0.0) && v.env > 1e-4) || (o.scrape > 0.0 && v.gated);
    let gone = v.steal <= 0.0 || v.fade < 1e-5 || (!fed && peak < 1e-5 && v.age > 0.05);
    if gone {
        v.stage = Stage::Off;
        v.re = [0.0; MODES];
        v.im = [0.0; MODES];
    }
}

/// A soft limit per voice: a wire to -9 dBFS, then a round knee that
/// never passes -6 dBFS.
#[inline]
fn soft(x: f32) -> f32 {
    const K: f32 = 0.35;
    const L: f32 = 0.5;
    let a = x.abs();
    if a <= K {
        x
    } else {
        let y = K + (L - K) * ((a - K) / (L - K)).tanh();
        y.copysign(x)
    }
}

#[cfg(test)]
#[path = "modal_tests.rs"]
mod tests;

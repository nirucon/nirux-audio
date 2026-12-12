//! Notes, ensembles and sections.
//!
//! Every played note owns a choir ensemble, a string ensemble and a few
//! brass voices. An ensemble voice is one singer or one player: a
//! band-limited sawtooth with its own static detune, slow drift, vibrato
//! (rate, depth and onset of its own), entry delay, onset scoop and
//! brightness. Voices do not get filters of their own: a voice sings into
//! one of four banks of its section (the singers of one part, the desks of
//! one string group), and the bank is a parallel resonator: vowel formants
//! for the choir, a wooden body for the strings, a bell for the brass. The
//! banks are linear, so every note shares them, and a whole choir costs
//! four formant filters, not one per singer. The global texture, the
//! master darkness filter and the effects follow.
// The voices are small parallel arrays walked by index.
#![allow(clippy::needless_range_loop)]
use super::dsp::*;
use super::fx::{Effects, FxParams, MAX_SLICE};
use super::params::*;
use super::tables::*;
use crate::dsp::db_to_gain;
use crate::plugin::{Note, NoteKind};

/// Samples per control update (1.3 ms at 48 kHz).
pub const CTL: usize = 64;
/// Note slots (held notes plus fading ones).
pub const NS: usize = 12;
/// Notes held at once before the oldest is stolen.
pub const PLAYING: usize = 8;
/// Ensemble voices per note and section at most.
pub const NU: usize = 8;
/// Parts per section (bass, tenor, alto, soprano; or violins to basses).
pub const NPART: usize = 4;
/// Banks per section: each part sits on two sides of its seat.
pub const NB: usize = 2 * NPART;
/// Brass voices per note.
pub const NBR: usize = 3;
/// Voices a section may have across all notes (more notes divide it,
/// like divisi in a real section).
pub const CAP: usize = 48;

/// Section gains, set by measurement so a full patch of each section
/// alone sits at about the same level.
const CHOIR_GAIN: f32 = 1.9;
const STRINGS_GAIN: f32 = 1.15;
const BRASS_GAIN: f32 = 0.55;
const TEXTURE_GAIN: f32 = 0.9;
/// The overall trim so the default patch on a chord is about -14 dBFS.
const OUT_TRIM_DB: f32 = -3.0;

#[inline]
fn hz(semis: f32) -> f32 {
    440.0 * ((semis - 69.0) * (1.0 / 12.0)).exp2()
}

#[inline]
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Constant-power gains for a pan -1..1 (unity in the middle).
#[inline]
fn pan_gains(p: f32) -> (f32, f32) {
    let a = (p.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (
        a.cos() * std::f32::consts::SQRT_2,
        a.sin() * std::f32::consts::SQRT_2,
    )
}

/// The settings of one control update, decoded.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub legato: bool,
    pub glide_s: f32,
    pub chord: usize,
    pub attack_s: f32,
    pub release_s: f32,
    pub vel_sens: f32,
    pub dynamics: f32,
    pub wheel_amt: f32,
    pub ensemble: usize,
    pub spread: f32,
    pub scatter: f32,
    pub vibrato: f32,
    pub vib_rate: f32,
    pub cluster: f32,
    pub motion: f32,
    pub choir: f32,
    pub choir_type: usize,
    pub vowel: f32,
    pub breath: f32,
    pub throat: f32,
    pub overtone: f32,
    pub choir_oct: f32,
    pub strings: f32,
    pub artic: usize,
    pub section: usize,
    pub bow: f32,
    pub ponti: f32,
    pub str_tone: f32,
    pub str_oct: f32,
    pub brass: f32,
    pub brass_tone: f32,
    pub brass_oct: f32,
    pub texture: f32,
    pub tex_kind: usize,
    pub tex_tone: f32,
    pub width: f32,
    pub darkness: f32,
}

impl Frame {
    pub fn new(v: &[f32]) -> Frame {
        let p = |i: usize| (v[i] * 0.01).clamp(0.0, 1.5);
        let lvl = |i: usize| p(i).min(1.0).powf(1.5);
        let ch = |i: usize, n: usize| (v[i].round().max(0.0) as usize).min(n - 1);
        let oct = |i: usize| 12.0 * (v[i].round() - 2.0);
        Frame {
            legato: v[MODE] >= 0.5,
            glide_s: v[GLIDE] * 0.001,
            chord: ch(CHORD, CHORDS.len()),
            attack_s: (v[ATTACK] * 0.001).max(0.004),
            release_s: (v[RELEASE] * 0.001).max(0.01),
            vel_sens: p(VELOCITY),
            dynamics: p(DYNAMICS),
            wheel_amt: p(WHEEL),
            ensemble: ch(ENSEMBLE, SIZES.len()) + 1,
            spread: p(SPREAD),
            scatter: p(SCATTER),
            vibrato: p(VIBRATO),
            vib_rate: v[VIB_RATE].clamp(1.0, 10.0),
            cluster: p(CLUSTER),
            motion: p(MOTION),
            choir: lvl(CHOIR),
            choir_type: ch(CHOIR_TYPE, CHOIR_TYPES.len()),
            vowel: p(VOWEL).min(1.0),
            breath: p(BREATH),
            throat: p(THROAT),
            overtone: p(OVERTONE),
            choir_oct: oct(CHOIR_OCT),
            strings: lvl(STRINGS),
            artic: ch(ARTIC, ARTICULATIONS.len()),
            section: ch(SECTION, DIVISI.len()),
            bow: p(BOW),
            ponti: p(PONTI),
            str_tone: p(STR_TONE),
            str_oct: oct(STR_OCT),
            brass: lvl(BRASS),
            brass_tone: p(BRASS_TONE),
            brass_oct: oct(BRASS_OCT),
            texture: lvl(TEXTURE),
            tex_kind: ch(TEX_KIND, TEXTURES.len()),
            tex_tone: p(TEX_TONE),
            width: p(WIDTH),
            darkness: p(DARKNESS),
        }
    }
}

pub const ART_SUSTAIN: usize = 0;
pub const ART_MARCATO: usize = 1;
pub const ART_TREMOLO: usize = 2;
pub const ART_SPICCATO: usize = 3;

/// Envelope stages of one ensemble voice.
const WAIT: u8 = 0;
const RISE: u8 = 1;
const FALL: u8 = 2;

/// One ensemble of a note: up to eight singers or players.
#[derive(Clone, Copy, Debug)]
pub struct Unison {
    pub ph: [f32; NU],
    inc: [f32; NU],
    dinc: [f32; NU],
    pub amp: [f32; NU],
    damp: [f32; NU],
    pub env: [f32; NU],
    prog: [f32; NU],
    stage: [u8; NU],
    lp: [f32; NU],
    lpa: [f32; NU],
    half: [f32; NU],
    pub bank: [u8; NU],
    /// Divisi offset (semitones) of this voice.
    pub offset: [f32; NU],
    detune: [f32; NU],
    vib_rate: [f32; NU],
    vib_ph: [f32; NU],
    vib_depth: [f32; NU],
    vib_onset: [f32; NU],
    delay: [f32; NU],
    att_mul: [f32; NU],
    drift: [Walk; NU],
    jit: [f32; NU],
    trem_rate: [f32; NU],
    trem_ph: [f32; NU],
    scoop: [f32; NU],
    /// The voice is part of the ensemble (fades on divisi changes).
    pub on: [f32; NU],
    /// The voice's pitch away from the note now, in cents (display).
    pub cents: [f32; NU],
    pub routed: bool,
    /// Just started: the ensemble is complete at once (no fade-in).
    fresh: bool,
}

impl Unison {
    fn new() -> Self {
        let mut r = Rng::new(1);
        let w = Walk::new(&mut r);
        Unison {
            ph: [0.0; NU],
            inc: [0.0; NU],
            dinc: [0.0; NU],
            amp: [0.0; NU],
            damp: [0.0; NU],
            env: [0.0; NU],
            prog: [0.0; NU],
            stage: [WAIT; NU],
            lp: [0.0; NU],
            lpa: [1.0; NU],
            half: [0.0; NU],
            bank: [0; NU],
            offset: [0.0; NU],
            detune: [0.0; NU],
            vib_rate: [5.0; NU],
            vib_ph: [0.0; NU],
            vib_depth: [1.0; NU],
            vib_onset: [0.3; NU],
            delay: [0.0; NU],
            att_mul: [1.0; NU],
            drift: [w; NU],
            jit: [0.0; NU],
            trem_rate: [13.0; NU],
            trem_ph: [0.0; NU],
            scoop: [0.0; NU],
            on: [0.0; NU],
            cents: [0.0; NU],
            routed: false,
            fresh: false,
        }
    }

    /// A fresh entry of every voice (a new note, or the same key again).
    fn start(&mut self, rng: &mut Rng, retrigger: bool) {
        for k in 0..NU {
            if !retrigger || self.env[k] < 1e-3 {
                self.ph[k] = rng.unit();
                self.inc[k] = 0.0;
                self.lp[k] = 0.0;
                self.half[k] = 0.0;
                self.env[k] = 0.0;
                self.prog[k] = 0.0;
                self.amp[k] = 0.0;
                self.drift[k] = Walk::new(rng);
                self.vib_ph[k] = rng.unit();
                self.trem_ph[k] = rng.unit();
            } else {
                // Again while it still sounds: rise from where it is.
                self.prog[k] = self.env[k].clamp(0.0, 1.0);
            }
            self.stage[k] = WAIT;
            self.detune[k] = SPREAD_POS[k] + 0.15 * rng.bi();
            self.vib_rate[k] = 0.82 + 0.36 * rng.unit();
            self.vib_depth[k] = 0.55 + 0.9 * rng.unit();
            self.vib_onset[k] = 0.15 + 0.6 * rng.unit();
            self.delay[k] = if k == 0 { 0.0 } else { rng.unit() };
            self.att_mul[k] = 0.7 + 0.6 * rng.unit();
            self.trem_rate[k] = 11.0 + 5.0 * rng.unit();
            self.scoop[k] = -(0.4 + 0.6 * rng.unit());
            self.jit[k] = 0.0;
        }
        self.routed = false;
        self.fresh = !retrigger;
    }

    /// Route each voice to a bank by register: a voice goes to the part
    /// (bank) that sings or plays its pitch best, the voices of one note
    /// spread over the nearest parts.
    fn route(&mut self, key: f32, seats: &Seating) {
        for k in 0..NU {
            let p = key + self.offset[k];
            let mut w = [0.0f32; NPART];
            let mut sum = 0.0;
            for b in 0..NPART {
                let d = (p - seats.centre[b]) / 8.0;
                w[b] = (-d * d).exp() + 1e-4;
                sum += w[b];
            }
            // An even spread for any ensemble size (golden ratio steps).
            let u = fract(0.31 + 0.618_034 * k as f32) * sum;
            let mut acc = 0.0;
            let mut pick = NPART - 1;
            for b in 0..NPART {
                acc += w[b];
                if u < acc {
                    pick = b;
                    break;
                }
            }
            // Alternate sides of the part's seat.
            self.bank[k] = (2 * pick + k % 2) as u8;
        }
        self.routed = true;
    }

    fn quiet(&self) -> bool {
        (0..NU).all(|k| self.env[k] < 1e-4 && self.amp[k].abs() < 1e-5)
    }

    fn silence(&mut self) {
        self.env = [0.0; NU];
        self.amp = [0.0; NU];
        self.damp = [0.0; NU];
        self.stage = [FALL; NU];
    }

    pub fn level(&self) -> f32 {
        let mut m = 0.0f32;
        for k in 0..NU {
            m = m.max(self.env[k] * self.on[k]);
        }
        m
    }
}

/// What a section's voices read at a control update.
struct SectionCtl {
    /// The note's pitch with octave and bend (semitones).
    base: f32,
    n: usize,
    gain: f32,
    attack_s: f32,
    /// Release multiplier per control step.
    kr: f32,
    spread_c: f32,
    scatter: f32,
    vib_c: f32,
    vib_rate: f32,
    cluster: f32,
    motion: f32,
    gate: bool,
    age: f32,
    accent: f32,
    artic: usize,
    /// Brightness: (times the pitch, fixed Hz).
    bright: (f32, f32),
    jitter_c: f32,
    scoop_c: f32,
    dt: f32,
    sr: f32,
    is_strings: bool,
}

impl Unison {
    fn control(&mut self, c: &SectionCtl, rng: &mut Rng) {
        let k_on = 1.0 - (-c.dt / 0.04).exp();
        let short = c.is_strings && c.artic == ART_SPICCATO;
        let marc = c.is_strings && c.artic == ART_MARCATO;
        let inv = 1.0 / (c.n.max(1) as f32).sqrt();
        let max_delay = if short || marc { 0.025 } else { 0.15 } * c.scatter;
        for k in 0..NU {
            let want = if k < c.n { 1.0 } else { 0.0 };
            if self.fresh {
                self.on[k] = want;
            }
            self.on[k] += (want - self.on[k]) * k_on;
            if want == 0.0 && self.on[k] < 1e-3 {
                self.on[k] = 0.0;
            }
            // ---- envelope
            match self.stage[k] {
                WAIT => {
                    if c.gate && c.age >= self.delay[k] * max_delay {
                        self.stage[k] = RISE;
                    } else if !c.gate {
                        self.stage[k] = FALL;
                    }
                }
                RISE if !c.gate => self.stage[k] = FALL,
                _ => {}
            }
            match self.stage[k] {
                RISE => {
                    let att = if short {
                        0.004
                    } else if marc {
                        c.attack_s.min(0.03)
                    } else {
                        c.attack_s * (1.0 + (self.att_mul[k] - 1.0) * c.scatter)
                    };
                    self.prog[k] = (self.prog[k] + c.dt / att.max(0.002)).min(1.0);
                    self.env[k] = if att < 0.05 {
                        self.prog[k]
                    } else {
                        smooth(self.prog[k])
                    };
                    if short && self.prog[k] >= 1.0 {
                        self.stage[k] = FALL;
                    }
                }
                FALL => {
                    let kr = if short {
                        // Spiccato: a bounce that dies within a third
                        // of a second, or the release if shorter.
                        c.kr.min((-6.9 * c.dt / 0.3).exp())
                    } else {
                        c.kr
                    };
                    self.env[k] *= kr;
                    if self.env[k] < 1e-5 {
                        self.env[k] = 0.0;
                    }
                }
                _ => {}
            }
            let live = self.on[k] > 0.0 && (self.env[k] > 0.0 || self.stage[k] != FALL);
            if !live && self.amp[k].abs() < 1e-6 {
                self.amp[k] = 0.0;
                self.damp[k] = 0.0;
                self.dinc[k] = 0.0;
                continue;
            }
            // ---- pitch
            let t_on = c.age - self.delay[k] * max_delay;
            let onset = ((t_on - self.vib_onset[k]) / 0.8).clamp(0.0, 1.0);
            self.vib_ph[k] = fract(self.vib_ph[k] + self.vib_rate[k] * c.vib_rate * c.dt);
            let vib = sin01(self.vib_ph[k]) * c.vib_c * self.vib_depth[k] * onset;
            let d = self.drift[k].step(rng, c.dt, 2.5 - 1.2 * c.motion);
            let drift = (2.0 * d - 1.0) * (1.5 + 7.0 * c.scatter);
            if c.jitter_c > 0.0 {
                self.jit[k] += (rng.bi() * c.jitter_c - self.jit[k]) * 0.35;
            } else {
                self.jit[k] = 0.0;
            }
            let scoop = if t_on < 0.6 {
                self.scoop[k] * c.scoop_c * (-(t_on.max(0.0)) / 0.09).exp()
            } else {
                0.0
            };
            let cents = c.spread_c * self.detune[k]
                + c.cluster * 100.0 * CLUSTER_SEMIS[k]
                + vib
                + drift
                + self.jit[k]
                + scoop;
            self.cents[k] = cents;
            let f = hz(c.base + self.offset[k] + cents * 0.01);
            let inc = (f / c.sr).min(0.45);
            if self.inc[k] <= 0.0 {
                self.inc[k] = inc;
                self.dinc[k] = 0.0;
            } else {
                self.dinc[k] = (inc - self.inc[k]) / CTL as f32;
            }
            // ---- brightness
            let fc = f * c.bright.0 + c.bright.1;
            self.lpa[k] = one_pole(c.sr, fc);
            // ---- level
            let mut g = self.env[k] * self.on[k] * c.gain * inv;
            if c.is_strings && c.artic == ART_TREMOLO {
                self.trem_ph[k] = fract(self.trem_ph[k] + self.trem_rate[k] * c.dt);
                let s = sin01(0.5 * self.trem_ph[k]);
                g *= 0.2 + 0.95 * s * s;
            }
            if marc {
                g *= 0.72 + 0.6 * c.accent;
            }
            // Very high voices fade before the top of the band.
            g *= ((0.45 - inc) / 0.1).clamp(0.0, 1.0);
            self.damp[k] = (g - self.amp[k]) / CTL as f32;
        }
        self.fresh = false;
    }

    /// Sing or play `n` samples into the banks. `noise` is one noise
    /// buffer per bank; `air` (steady) and `pulse` (with the cycle) set the
    /// breath or bow noise; `throat` the undertone; `pulse4` shapes the
    /// noise burst with the fourth power of the phase (the bow's slip).
    #[allow(clippy::too_many_arguments)]
    fn render(
        &mut self,
        banks: &mut [[f32; CTL]; NB],
        noise: &[[f32; CTL]],
        n: usize,
        air: f32,
        pulse: f32,
        throat: f32,
        pulse4: bool,
    ) {
        for k in 0..NU {
            if self.amp[k] == 0.0 && self.damp[k] == 0.0 {
                continue;
            }
            let b = self.bank[k] as usize;
            let out = &mut banks[b];
            let nz = &noise[b];
            let (mut p, mut inc, dinc) = (self.ph[k], self.inc[k], self.dinc[k]);
            let (mut a, da) = (self.amp[k], self.damp[k]);
            let (mut lp, lpa) = (self.lp[k], self.lpa[k]);
            let mut half = self.half[k];
            if throat > 0.0 {
                for i in 0..n {
                    p += inc;
                    if p >= 1.0 {
                        p -= 1.0;
                        half = 1.0 - half;
                    }
                    let saw = 2.0 * p - 1.0 - blep(p, inc);
                    let s = saw * (1.0 + throat * sin01(0.5 * (half + p)));
                    lp += lpa * (s - lp);
                    let w = p * p;
                    out[i] += a * (lp + nz[i] * (air + pulse * w));
                    a += da;
                    inc += dinc;
                }
            } else if pulse4 {
                for i in 0..n {
                    p += inc;
                    if p >= 1.0 {
                        p -= 1.0;
                    }
                    let saw = 2.0 * p - 1.0 - blep(p, inc);
                    lp += lpa * (saw - lp);
                    let w = p * p;
                    out[i] += a * (lp + nz[i] * (air + pulse * w * w));
                    a += da;
                    inc += dinc;
                }
            } else {
                for i in 0..n {
                    p += inc;
                    if p >= 1.0 {
                        p -= 1.0;
                        half = 1.0 - half;
                    }
                    let saw = 2.0 * p - 1.0 - blep(p, inc);
                    lp += lpa * (saw - lp);
                    out[i] += a * (lp + nz[i] * (air + pulse * p * p));
                    a += da;
                    inc += dinc;
                }
            }
            self.ph[k] = p;
            self.inc[k] = inc;
            self.amp[k] = a;
            self.lp[k] = lp;
            self.half[k] = half;
            if self.env[k] == 0.0 && (self.on[k] == 0.0 || self.stage[k] == FALL) {
                // Arrived at silence: stop exactly.
                if a.abs() < 1e-6 {
                    self.amp[k] = 0.0;
                    self.damp[k] = 0.0;
                }
            }
        }
    }
}

/// The brass voices of one note: a few saws through a low-pass that
/// opens with the swell (a horn gets brassier as it gets louder).
#[derive(Clone, Copy, Debug)]
pub struct Brass {
    ph: [f32; NBR],
    inc: [f32; NBR],
    dinc: [f32; NBR],
    pub amp: f32,
    damp: f32,
    pub env: f32,
    prog: f32,
    rising: bool,
    svf: Svf,
    c: [f32; 4],
    detune: [f32; NBR],
}

impl Brass {
    fn new() -> Self {
        Brass {
            ph: [0.0; NBR],
            inc: [0.0; NBR],
            dinc: [0.0; NBR],
            amp: 0.0,
            damp: 0.0,
            env: 0.0,
            prog: 0.0,
            rising: false,
            svf: Svf::default(),
            c: [0.0; 4],
            detune: [0.0, -1.0, 1.0],
        }
    }
    fn start(&mut self, rng: &mut Rng) {
        if self.env < 1e-3 {
            for k in 0..NBR {
                self.ph[k] = rng.unit();
                self.inc[k] = 0.0;
            }
            self.svf.reset();
            self.env = 0.0;
            self.amp = 0.0;
            self.prog = 0.0;
        } else {
            self.prog = self.env.clamp(0.0, 1.0);
        }
        self.rising = true;
        for k in 1..NBR {
            self.detune[k] = (if k == 1 { -1.0 } else { 1.0 }) * (0.6 + 0.4 * rng.unit());
        }
    }
    fn quiet(&self) -> bool {
        self.env < 1e-4 && self.amp.abs() < 1e-5
    }
}

/// One note.
#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub active: bool,
    /// The key that plays it (note-offs match this).
    pub key: u8,
    /// Chord member: semitones above the key.
    pub interval: i32,
    /// The sounding pitch (semitones) and where a glide goes.
    pub pitch: f32,
    target: f32,
    pub vel: f32,
    pub down: bool,
    pub gate: bool,
    stolen: bool,
    pub order: u64,
    pub age: f32,
    accent: f32,
    pub choir: Unison,
    pub strings: Unison,
    pub brass: Brass,
    rng: Rng,
}

impl Slot {
    fn new() -> Self {
        Slot {
            active: false,
            key: 0,
            interval: 0,
            pitch: 60.0,
            target: 60.0,
            vel: 0.0,
            down: false,
            gate: false,
            stolen: false,
            order: 0,
            age: 0.0,
            accent: 0.0,
            choir: Unison::new(),
            strings: Unison::new(),
            brass: Brass::new(),
            rng: Rng::new(7),
        }
    }

    fn start(
        &mut self,
        key: u8,
        interval: i32,
        pitch: f32,
        from: Option<f32>,
        vel: f32,
        order: u64,
    ) {
        let again = self.active && !self.stolen;
        self.rng = Rng::new((order as u32).wrapping_mul(0x9e37_79b9) ^ ((key as u32) << 8));
        self.active = true;
        self.key = key;
        self.interval = interval;
        self.target = pitch;
        self.pitch = from.unwrap_or(pitch);
        self.vel = vel;
        self.down = true;
        self.gate = true;
        self.stolen = false;
        self.order = order;
        self.age = 0.0;
        self.accent = vel;
        self.choir.start(&mut self.rng, again);
        self.strings.start(&mut self.rng, again);
        self.brass.start(&mut self.rng);
    }

    fn release(&mut self) {
        self.gate = false;
    }

    /// Stop fast (stolen or choked), without a click.
    fn steal(&mut self) {
        self.gate = false;
        self.stolen = true;
    }

    fn quiet(&self) -> bool {
        self.choir.quiet() && self.strings.quiet() && self.brass.quiet()
    }

    pub fn level(&self) -> f32 {
        self.choir
            .level()
            .max(self.strings.level())
            .max(self.brass.env)
    }
}

/// The wind, rumble, cavern or embers under the sections.
struct Texture {
    rng: Rng,
    walk: [Walk; 4],
    svf: [Svf; 4],
    c: [[f32; 4]; 4],
    gain: [f32; 4],
    comb: [Box<[f32]>; 2],
    comb_w: usize,
    comb_len: f32,
    comb_lp: [f32; 2],
    crackle: [f32; 2],
    env: f32,
    amp: f32,
    damp: f32,
    kind: usize,
    pub level: f32,
}

impl Texture {
    fn new(sr: f32) -> Self {
        let mut rng = Rng::new(0x51ed);
        let walk = [
            Walk::new(&mut rng),
            Walk::new(&mut rng),
            Walk::new(&mut rng),
            Walk::new(&mut rng),
        ];
        let n = ((sr / 18.0) as usize + 8).next_power_of_two();
        Texture {
            rng,
            walk,
            svf: [Svf::default(); 4],
            c: [[0.0; 4]; 4],
            gain: [0.0; 4],
            comb: [
                vec![0.0; n].into_boxed_slice(),
                vec![0.0; n].into_boxed_slice(),
            ],
            comb_w: 0,
            comb_len: 100.0,
            comb_lp: [0.0; 2],
            crackle: [0.0; 2],
            env: 0.0,
            amp: 0.0,
            damp: 0.0,
            kind: 0,
            level: 0.0,
        }
    }

    fn reset(&mut self) {
        for s in self.svf.iter_mut() {
            s.reset();
        }
        for c in self.comb.iter_mut() {
            c.fill(0.0);
        }
        self.comb_lp = [0.0; 2];
        self.crackle = [0.0; 2];
        self.env = 0.0;
        self.amp = 0.0;
        self.damp = 0.0;
    }

    /// `target` 0..1 (how much the notes sound), `low` the lowest pitch.
    fn control(&mut self, fr: &Frame, target: f32, low: f32, dt: f32, sr: f32) {
        let a = 1.0 - (-dt / 0.25).exp();
        self.env += (target - self.env) * a;
        if self.env < 1e-5 && target == 0.0 {
            self.env = 0.0;
        }
        if fr.tex_kind != self.kind {
            self.kind = fr.tex_kind;
            for s in self.svf.iter_mut() {
                s.reset();
            }
        }
        let m = 0.3 + fr.motion;
        let rng = &mut self.rng;
        let w0 = self.walk[0].step(rng, dt, 7.0 / m);
        let w1 = self.walk[1].step(rng, dt, 9.0 / m);
        let gust = self.walk[2].step(rng, dt, 3.0 / m);
        let w3 = self.walk[3].step(rng, dt, 11.0 / m);
        let tone = fr.tex_tone;
        let lift = (tone * 2.0 - 1.0) * 1.2;
        let g = fr.texture * TEXTURE_GAIN;
        match self.kind {
            // Wind: two wandering band-passes per side, with gusts.
            0 => {
                let f = [
                    280.0 * (1.6 * w0 + lift).exp2(),
                    700.0 * (1.4 * w1 + lift).exp2(),
                    330.0 * (1.6 * w3 + lift).exp2(),
                    820.0 * (1.4 * (1.0 - w0) + lift).exp2(),
                ];
                for i in 0..4 {
                    self.c[i] = svf_coefs(sr, f[i], 0.35);
                    // Band noise power grows with the bandwidth.
                    self.gain[i] = 0.9 * (0.35f32).sqrt() * (300.0 / f[i]).sqrt().min(1.5);
                }
                self.amp_target(g * (0.45 + 0.75 * gust), dt);
            }
            // Rumble: low noise, slow swells.
            1 => {
                let f = [
                    55.0 * (0.8 * w0 + 0.5 * lift).exp2(),
                    90.0 * (0.8 * w1 + 0.5 * lift).exp2(),
                    60.0 * (0.8 * w3 + 0.5 * lift).exp2(),
                    95.0 * (0.8 * (1.0 - w1) + 0.5 * lift).exp2(),
                ];
                for i in 0..4 {
                    self.c[i] = svf_coefs(sr, f[i], 1.0);
                    self.gain[i] = 1.5;
                }
                self.amp_target(g * (0.5 + 0.7 * gust), dt);
            }
            // Cavern: breath through a pipe tuned to the lowest note.
            2 => {
                let f = hz(low - 12.0).clamp(25.0, 400.0);
                let want = (sr / f).min(self.comb[0].len() as f32 - 4.0);
                self.comb_len += (want - self.comb_len) * (1.0 - (-dt / 0.3).exp());
                let fc = 900.0 * (lift + 0.8 * w0).exp2();
                self.c[0] = svf_coefs(sr, fc, 0.7);
                self.c[1] = svf_coefs(sr, fc * 1.2, 0.7);
                self.gain[0] = 0.6;
                self.gain[1] = 0.6;
                self.amp_target(g * (0.6 + 0.5 * gust), dt);
            }
            // Embers: crackle and the roar of a fire.
            _ => {
                let fc = 2600.0 * (lift + 0.5 * w0).exp2();
                self.c[0] = svf_coefs(sr, fc, 0.5);
                self.c[1] = svf_coefs(sr, fc * 1.3, 0.5);
                self.c[2] = svf_coefs(sr, 180.0 * (0.5 * lift + 0.6 * w1).exp2(), 0.9);
                self.c[3] = svf_coefs(sr, 240.0 * (0.5 * lift + 0.6 * w3).exp2(), 0.9);
                self.gain = [1.0, 1.0, 1.6, 1.6];
                self.amp_target(g * (0.6 + 0.5 * gust), dt);
            }
        }
    }

    fn amp_target(&mut self, g: f32, _dt: f32) {
        let t = g * self.env;
        self.damp = (t - self.amp) / CTL as f32;
    }

    fn quiet(&self) -> bool {
        self.amp.abs() < 1e-6 && self.damp.abs() < 1e-9 && self.env == 0.0
    }

    fn render(&mut self, n: usize, l: &mut [f32], r: &mut [f32], sr: f32) {
        if self.quiet() {
            self.amp = 0.0;
            self.level = 0.0;
            return;
        }
        let mut sq = 0.0;
        for i in 0..n {
            let a = self.amp;
            self.amp += self.damp;
            let (yl, yr) = match self.kind {
                0 | 1 => {
                    let mut out = [0.0f32; 2];
                    for k in 0..4 {
                        let x = self.rng.bi();
                        let (lo, bp) = self.svf[k].tick(x, &self.c[k]);
                        let y = if self.kind == 0 { bp } else { lo * 0.5 };
                        out[k & 1] += y * self.gain[k];
                    }
                    (out[0], out[1])
                }
                2 => {
                    let mut out = [0.0f32; 2];
                    let d = self.comb_len;
                    let di = d as usize;
                    let f = d - di as f32;
                    let mask = self.comb[0].len() - 1;
                    for c in 0..2 {
                        let x = self.rng.bi();
                        let (_, bp) = self.svf[c].tick(x, &self.c[c]);
                        let buf = &self.comb[c];
                        let a0 = buf[self.comb_w.wrapping_sub(di) & mask];
                        let a1 = buf[self.comb_w.wrapping_sub(di + 1) & mask];
                        let fb = a0 + (a1 - a0) * f;
                        self.comb_lp[c] += 0.35 * (fb - self.comb_lp[c]);
                        let y = bp * self.gain[c] + 0.94 * self.comb_lp[c];
                        self.comb[c][self.comb_w & mask] = y;
                        out[c] = y * 0.35;
                    }
                    self.comb_w = self.comb_w.wrapping_add(1);
                    (out[0], out[1])
                }
                _ => {
                    let mut out = [0.0f32; 2];
                    for c in 0..2 {
                        if self.rng.unit() < 40.0 / sr {
                            self.crackle[c] += (0.4 + self.rng.unit()) * 1.6;
                        }
                        let x = self.rng.bi() * self.crackle[c];
                        self.crackle[c] *= 0.996;
                        let (_, hi) = self.svf[c].tick(x, &self.c[c]);
                        let (roar, _) = self.svf[2 + c].tick(self.rng.bi(), &self.c[2 + c]);
                        out[c] = hi * self.gain[c] + roar * self.gain[2 + c];
                    }
                    (out[0], out[1])
                }
            };
            let (yl, yr) = (yl * a, yr * a);
            l[i] += yl;
            r[i] += yr;
            sq += yl * yl + yr * yr;
        }
        self.level = sq;
    }
}

pub struct Engine {
    sr: f32,
    pub slots: [Slot; NS],
    order: u64,
    hold: bool,
    sustain: bool,
    /// The mod wheel, once the host has sent one.
    wheel: Option<f32>,
    expression: f32,
    bend: f32,
    bend_target: f32,
    /// Keys held, oldest first (legato).
    stack: [u8; 16],
    stack_len: usize,
    last_pitch: Option<f32>,
    pub fr: Frame,
    pub dyn_now: f32,
    choir_banks: [Bank; NB],
    string_banks: [Bank; NB],
    brass_banks: [Bank; 2],
    choir_in: [[f32; CTL]; NB],
    string_in: [[f32; CTL]; NB],
    brass_in: [[f32; CTL]; NB],
    brass_tmp: [f32; CTL],
    noise: [[f32; CTL]; 2 * NB],
    /// One generator per noise buffer, so how a block is cut up never
    /// changes the noise.
    noise_rng: [Rng; 2 * NB],
    bus: [[f32; CTL]; 2],
    texture: Texture,
    dark: [Svf; 2],
    dark_c: [f32; 4],
    dark_on: bool,
    fx: Option<Effects>,
    rng: Rng,
    vowel_walk: [Walk; NB],
    scale_walk: [Walk; NB],
    /// The overtone: the harmonic it sings now and where it goes.
    ot_h: f32,
    ot_target: f32,
    ot_wait: f32,
    pub ot_freq: f32,
    /// What the choir banks sing (vowel position 0..4) and the formants
    /// of the first bank, for the display.
    pub vowel_now: [f32; NB],
    pub formants: [Band; NBAND],
    pub choir_pan: [f32; NB],
    pub string_pan: [f32; NB],
    /// Smoothed RMS per section: choir, strings, brass, texture, hall.
    pub meters: [f32; 5],
    sq: [f32; 5],
    ctl_left: usize,
    pub tail_s: f32,
    /// Coefficient caches: the strings' tone, the brass tone, the step
    /// counter of the vowels.
    string_key: (f32, f32),
    brass_key: f32,
    dark_key: f32,
    /// The smoothed Vowel (0..1), -1 before the first update.
    vowel_s: f32,
    choir_step: u32,
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        let mut rng = Rng::new(0x5a17);
        let mut walks = || -> [Walk; NB] { std::array::from_fn(|_| Walk::new(&mut rng)) };
        let vowel_walk = walks();
        let scale_walk = walks();
        Engine {
            sr,
            slots: [Slot::new(); NS],
            order: 0,
            hold: false,
            sustain: false,
            wheel: None,
            expression: 1.0,
            bend: 0.0,
            bend_target: 0.0,
            stack: [0; 16],
            stack_len: 0,
            last_pitch: None,
            fr: Frame::default(),
            dyn_now: -1.0,
            choir_banks: [Bank::default(); NB],
            string_banks: [Bank::default(); NB],
            brass_banks: [Bank::default(); 2],
            choir_in: [[0.0; CTL]; NB],
            string_in: [[0.0; CTL]; NB],
            brass_in: [[0.0; CTL]; NB],
            brass_tmp: [0.0; CTL],
            noise: [[0.0; CTL]; 2 * NB],
            noise_rng: std::array::from_fn(|i| Rng::new(99 + i as u32)),
            bus: [[0.0; CTL]; 2],
            texture: Texture::new(sr),
            dark: [Svf::default(); 2],
            dark_c: [0.0; 4],
            dark_on: false,
            fx: Some(Effects::new(sr)),
            rng: Rng::new(0x77),
            vowel_walk,
            scale_walk,
            ot_h: 8.0,
            ot_target: 8.0,
            ot_wait: 0.0,
            ot_freq: 0.0,
            vowel_now: [0.0; NB],
            formants: [Band::default(); NBAND],
            choir_pan: [0.0; NB],
            string_pan: [0.0; NB],
            meters: [0.0; 5],
            sq: [0.0; 5],
            ctl_left: 0,
            tail_s: 3.0,
            string_key: (-1.0, -1.0),
            brass_key: -1.0,
            dark_key: -1.0,
            vowel_s: -1.0,
            choir_step: 0,
        }
    }

    /// An engine without its own effects (no tape, age or hall): for a
    /// host instrument that has its own. The output level still applies.
    pub fn new_dry(sr: f32) -> Self {
        Engine {
            fx: None,
            ..Engine::new(sr)
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    pub fn reset(&mut self) {
        for s in self.slots.iter_mut() {
            s.active = false;
            s.gate = false;
            s.down = false;
            s.choir.silence();
            s.strings.silence();
            s.brass = Brass::new();
        }
        for b in self
            .choir_banks
            .iter_mut()
            .chain(self.string_banks.iter_mut())
            .chain(self.brass_banks.iter_mut())
        {
            b.reset();
        }
        self.texture.reset();
        for d in self.dark.iter_mut() {
            d.reset();
        }
        if let Some(f) = self.fx.as_mut() {
            f.reset();
        }
        self.hold = false;
        self.sustain = false;
        self.wheel = None;
        self.expression = 1.0;
        self.bend = 0.0;
        self.bend_target = 0.0;
        self.stack_len = 0;
        self.last_pitch = None;
        self.meters = [0.0; 5];
        self.sq = [0.0; 5];
        self.ctl_left = 0;
    }

    /// Notes sounding (held or fading).
    pub fn sounding(&self) -> usize {
        self.slots.iter().filter(|s| s.active).count()
    }

    // ---------------------------------------------------------- notes

    fn note(&mut self, n: &Note) {
        match n.kind {
            NoteKind::On { key, velocity } => self.note_on(key, velocity),
            NoteKind::Off { key, .. } => self.note_off(key),
            NoteKind::Choke { key } => {
                self.unstack(key);
                for s in self.slots.iter_mut() {
                    if s.active && s.key == key {
                        s.down = false;
                        s.steal();
                    }
                }
            }
            NoteKind::Pressure(_) | NoteKind::PolyPressure { .. } | NoteKind::Program(_) => {}
            NoteKind::AllOff { .. } => {
                self.stack_len = 0;
                for s in self.slots.iter_mut() {
                    s.down = false;
                    if s.active {
                        s.steal();
                    }
                }
            }
            NoteKind::Bend(b) => self.bend_target = 2.0 * b.clamp(-1.0, 1.0),
            NoteKind::Cc(1, x) => self.wheel = Some(x.clamp(0.0, 1.0)),
            NoteKind::Cc(11, x) => self.expression = x.clamp(0.0, 1.0),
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
        // Start new notes at once rather than at the next control step.
        self.ctl_left = 0;
    }

    fn unstack(&mut self, key: u8) {
        if let Some(i) = self.stack[..self.stack_len].iter().position(|&k| k == key) {
            self.stack.copy_within(i + 1..self.stack_len, i);
            self.stack_len -= 1;
        }
    }

    fn release_unheld(&mut self) {
        if self.hold || self.sustain {
            return;
        }
        for s in self.slots.iter_mut() {
            if s.active && !s.down && s.gate {
                s.release();
            }
        }
    }

    fn note_off(&mut self, key: u8) {
        let was_top = self.stack_len > 0 && self.stack[self.stack_len - 1] == key;
        self.unstack(key);
        if self.fr.legato {
            if was_top && self.stack_len > 0 {
                // Back to the key still held: glide there.
                let back = self.stack[self.stack_len - 1];
                self.retarget(back);
                return;
            }
            if self.stack_len > 0 {
                return;
            }
        }
        let latched = self.hold || self.sustain;
        for s in self.slots.iter_mut() {
            if s.active && s.down && (s.key == key || self.fr.legato) {
                s.down = false;
                if !latched {
                    s.release();
                }
            }
        }
    }

    /// Legato: move the sounding line to `key` without a new attack.
    fn retarget(&mut self, key: u8) {
        for s in self.slots.iter_mut() {
            if s.active && s.gate && !s.stolen {
                s.key = key;
                s.down = true;
                s.target = key as f32 + s.interval as f32;
                if self.fr.glide_s <= 0.0 {
                    s.pitch = s.target;
                }
                s.choir.routed = false;
                s.strings.routed = false;
            }
        }
        self.last_pitch = Some(key as f32);
    }

    fn note_on(&mut self, key: u8, vel: f32) {
        let vel = vel.clamp(0.0, 1.0);
        let fresh_hands = !self.slots.iter().any(|s| s.active && s.down);
        if self.stack_len < self.stack.len() {
            self.unstack(key);
            self.stack[self.stack_len] = key;
            self.stack_len += 1;
        }
        let latched = self.hold || self.sustain;
        if latched && fresh_hands {
            // A new chord after the hands left the keys: the held one goes.
            for s in self.slots.iter_mut() {
                if s.active && s.gate {
                    s.release();
                }
            }
        }
        if self.fr.legato && self.slots.iter().any(|s| s.active && s.gate && !s.stolen) {
            self.retarget(key);
            return;
        }
        let from = if self.fr.legato && self.fr.glide_s > 0.0 {
            self.last_pitch
        } else {
            None
        };
        let chord = CHORD_NOTES[self.fr.chord];
        if self.fr.legato {
            // A legato line is one note (or one chord): the old one goes.
            for s in self.slots.iter_mut() {
                if s.active && s.gate {
                    s.steal();
                }
            }
        }
        for &iv in chord {
            let pitch = key as f32 + iv as f32;
            self.start_slot(key, iv, pitch, from.map(|f| f + iv as f32), vel);
        }
        self.last_pitch = Some(key as f32);
    }

    fn start_slot(&mut self, key: u8, interval: i32, pitch: f32, from: Option<f32>, vel: f32) {
        self.order += 1;
        let order = self.order;
        // The same note fading: take it again.
        if let Some(s) = self
            .slots
            .iter_mut()
            .find(|s| s.active && !s.stolen && s.key == key && s.interval == interval)
        {
            s.start(key, interval, pitch, from, vel, order);
            return;
        }
        let playing = self.slots.iter().filter(|s| s.active && s.gate).count();
        if playing >= PLAYING {
            if let Some(i) = self
                .slots
                .iter()
                .enumerate()
                .filter(|(_, s)| s.active && s.gate)
                .min_by_key(|(_, s)| s.order)
                .map(|(i, _)| i)
            {
                self.slots[i].steal();
            }
        }
        let slot = self
            .slots
            .iter()
            .position(|s| !s.active)
            .or_else(|| {
                self.slots
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| !s.gate)
                    .min_by(|(_, a), (_, b)| {
                        a.level()
                            .partial_cmp(&b.level())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);
        let s = &mut self.slots[slot];
        if s.active && !s.gate {
            // Taking over a fading note: start clean.
            s.active = false;
            s.choir.silence();
            s.strings.silence();
            s.brass = Brass::new();
        }
        s.start(key, interval, pitch, from, vel, order);
    }

    // ---------------------------------------------------------- control

    fn control(&mut self, values: &[f32]) {
        let fr = Frame::new(values);
        if fr.legato != self.fr.legato {
            self.stack_len = 0;
        }
        self.fr = fr;
        let hold = values[HOLD] >= 0.5;
        if self.hold && !hold {
            self.hold = false;
            self.release_unheld();
        }
        self.hold = hold;
        let sr = self.sr;
        let dt = CTL as f32 / sr;
        let rng = &mut self.rng;
        // ---- dynamics: the knob, or the wheel once it moved
        let want = match self.wheel {
            Some(w) => fr.dynamics + (w - fr.dynamics) * fr.wheel_amt.min(1.0),
            None => fr.dynamics,
        }
        .clamp(0.0, 1.0);
        if self.dyn_now < 0.0 {
            self.dyn_now = want;
        }
        self.dyn_now += (want - self.dyn_now) * (1.0 - (-dt / 0.06).exp());
        let dy = self.dyn_now;
        let dyn_gain = db_to_gain(-18.0 * (1.0 - dy)) * self.expression;
        self.bend += (self.bend_target - self.bend) * (1.0 - (-dt / 0.01).exp());
        let kr = (-6.9 * dt / fr.release_s).exp();
        let glide_k = if fr.glide_s > 0.0 {
            1.0 - (-dt / (fr.glide_s * 0.35)).exp()
        } else {
            1.0
        };

        // ---- divisi: the ensemble shares a section of CAP voices
        let active = self
            .slots
            .iter()
            .filter(|s| s.active && s.gate)
            .count()
            .max(1);
        let n_sec = fr.ensemble.min((CAP / active).max(1));

        // ---- the choir banks
        let seats = &CHOIR_SEATS[fr.choir_type];
        let ghost = fr.choir_type == 4;
        let monks = fr.choir_type == 3;
        let m = fr.motion;
        let lowest_choir = self
            .slots
            .iter()
            .filter(|s| s.active && s.gate)
            .map(|s| s.pitch)
            .fold(f32::MAX, f32::min);
        if fr.overtone > 0.0 && lowest_choir < f32::MAX {
            // The overtone melody: harmonics 6 to 12 of the lowest note.
            self.ot_wait -= dt;
            if self.ot_wait <= 0.0 {
                const H: [f32; 6] = [6.0, 8.0, 9.0, 10.0, 12.0, 8.0];
                self.ot_target = H[(rng.unit() * 6.0) as usize % 6];
                self.ot_wait = (1.2 + 3.5 * rng.unit()) / (0.25 + m);
            }
            self.ot_h += (self.ot_target - self.ot_h) * (1.0 - (-dt / 0.12).exp());
            let f0 = hz(lowest_choir + fr.choir_oct + self.bend);
            // Keep the whistle in its singing range (about 0.7 to 2.6 kHz).
            let mut f = f0 * self.ot_h.round().max(1.0);
            let h_glide = self.ot_h - self.ot_h.round();
            f *= 1.0 + h_glide / self.ot_h.max(1.0);
            while f > 2600.0 {
                f *= 0.5;
            }
            while f < 700.0 && f > 1.0 {
                f *= 2.0;
            }
            self.ot_freq = f;
        } else {
            self.ot_freq = 0.0;
        }
        // The vowels move slowly: new formants every fourth step, and
        // only while the choir sings.
        let choir_live = fr.choir > 0.0 || self.slots.iter().any(|s| s.active && !s.choir.quiet());
        self.choir_step = self.choir_step.wrapping_add(1);
        let choir_now = choir_live && (self.choir_step % 4 == 1 || self.choir_banks[0].bands == 0);
        if choir_now {
            // The Vowel control glides (fast automation must not step).
            if self.vowel_s < 0.0 {
                self.vowel_s = fr.vowel;
            }
            self.vowel_s += (fr.vowel - self.vowel_s) * (1.0 - (-4.0 * dt / 0.06).exp());
        }
        for b in 0..NB {
            if !choir_now {
                break;
            }
            let (part, side) = (b / 2, (b % 2) as f32 * 2.0 - 1.0);
            let vw = self.vowel_walk[b].step(rng, 4.0 * dt, 6.0 - 3.5 * m);
            let sw = self.scale_walk[b].step(rng, 4.0 * dt, 8.0 - 4.0 * m);
            let x = (self.vowel_s * 4.0 + m * 0.45 * (2.0 * vw - 1.0)).clamp(0.0, 4.0);
            self.vowel_now[b] = x;
            // Two singers of a part never have the same tract.
            let scale = seats.scale[part]
                * (1.0 + 0.012 * side)
                * (1.0 + 0.03 * m * (2.0 * sw - 1.0))
                * (1.0 - 0.06 * fr.throat);
            let bw =
                (1.0 + 0.4 * fr.breath + if ghost { 0.6 } else { 0.0 }) * (1.0 + 0.3 * fr.throat);
            let v = vowel_bands(seats.table[part], x, scale, bw);
            let mut bands = [Band::default(); NBAND];
            bands[..5].copy_from_slice(&v);
            if monks {
                // The ring of trained low voices: a strong singer's formant.
                for band in bands[2..5].iter_mut() {
                    band.g *= 2.0;
                }
            }
            let ot = fr.overtone.min(1.0);
            let count = if self.ot_freq > 0.0 {
                // The tongue gathers the second and third formants into
                // one narrow peak on a single harmonic.
                for band in bands[1..5].iter_mut() {
                    band.g *= 1.0 - 0.6 * ot;
                }
                bands[5] = Band {
                    f: self.ot_freq * (1.0 + 0.001 * b as f32),
                    bw: 12.0 + 3.0 * b as f32,
                    g: 10.0 * ot,
                };
                6
            } else {
                5
            };
            let bank = &mut self.choir_banks[b];
            bank.set(sr, &bands[..count]);
            bank.direct = 0.01 + if ghost { 0.05 } else { 0.0 };
            bank.lp_a = 1.0;
            if b == 0 {
                self.formants = bands;
                if count == 5 {
                    self.formants[5] = Band::default();
                }
            }
            self.choir_pan[b] = (seats.pan[part] + 0.4 * side).clamp(-1.0, 1.0) * fr.width;
        }
        // ---- the string banks: the bodies never change, the tone may
        let tone_key = (fr.str_tone, fr.ponti);
        let bodies = self.string_banks[0].bands == 0;
        let retone = tone_key != self.string_key;
        self.string_key = tone_key;
        for b in 0..NB {
            let part = b / 2;
            self.string_pan[b] =
                (STRING_SEATS.pan[part] + 0.9 * (b % 2) as f32 - 0.45).clamp(-1.0, 1.0) * fr.width;
            let bank = &mut self.string_banks[b];
            if retone || bodies {
                bank.lp_a = one_pole(sr, 3000.0 + 9000.0 * fr.str_tone);
                bank.set_hp(sr, 1700.0, 0.75 * fr.ponti.min(1.0));
            }
            if !bodies {
                continue;
            }
            let side = (b % 2) as f32 * 2.0 - 1.0;
            let body = &BODIES[STRING_SEATS.table[part]];
            // The two desks of a part: instruments a little apart.
            let size = 1.0 + 0.025 * side;
            let mut bands = [Band::default(); NBAND];
            for (i, &(f, bw, g)) in body.iter().enumerate() {
                bands[i] = Band { f: f * size, bw, g };
            }
            bank.set(sr, &bands);
            bank.direct = 0.3;
        }
        // ---- the brass bell
        let rebrass = self.brass_key != fr.brass_tone || self.brass_banks[0].bands == 0;
        self.brass_key = fr.brass_tone;
        for (b, bank) in self.brass_banks.iter_mut().enumerate() {
            if !rebrass {
                break;
            }
            let s = 1.0 + 0.04 * b as f32;
            bank.set(
                sr,
                &[
                    Band {
                        f: 300.0 * s,
                        bw: 160.0,
                        g: 0.7,
                    },
                    Band {
                        f: 950.0 * s,
                        bw: 500.0,
                        g: 0.9,
                    },
                    Band {
                        f: 2300.0 * s,
                        bw: 1000.0,
                        g: 0.35 + 0.4 * fr.brass_tone,
                    },
                ],
            );
            bank.direct = 0.45;
            bank.lp_a = 1.0;
        }

        // ---- every note
        let choir_gain = fr.choir * CHOIR_GAIN * dyn_gain;
        let string_gain = fr.strings * STRINGS_GAIN * dyn_gain;
        let brass_gain = fr.brass * BRASS_GAIN * dyn_gain;
        let mut tex_target = 0.0f32;
        let mut lowest = f32::MAX;
        let ghost_dark = if ghost { 0.5 } else { 1.0 };
        for s in self.slots.iter_mut() {
            if !s.active {
                continue;
            }
            s.age += dt;
            s.accent *= (-dt / 0.22).exp();
            if s.stolen {
                s.gate = false;
            }
            s.pitch += (s.target - s.pitch) * glide_k;
            let vel_gain = db_to_gain(-(1.0 - s.vel) * 20.0 * fr.vel_sens.min(1.0));
            let accent = s.accent * fr.vel_sens.clamp(0.3, 1.0);
            let kr_s = if s.stolen {
                (-6.9 * dt / 0.03).exp()
            } else {
                kr
            };
            // Divisi offsets of the strings.
            for k in 0..NU {
                s.strings.offset[k] = match fr.section {
                    1 if k % 2 == 1 => -12.0,
                    2 if k % 2 == 1 => 12.0,
                    3 if k % 2 == 1 => 7.0,
                    4 if k % 4 == 1 => -12.0,
                    4 if k % 4 == 3 => 12.0,
                    _ => 0.0,
                };
                s.choir.offset[k] = 0.0;
            }
            if !s.choir.routed {
                s.choir.route(s.pitch + fr.choir_oct, seats);
            }
            if !s.strings.routed {
                s.strings.route(s.pitch + fr.str_oct, &STRING_SEATS);
            }
            let common = |base: f32, gain: f32, is_strings: bool| SectionCtl {
                base: base + self.bend,
                n: n_sec,
                gain: gain * vel_gain,
                attack_s: fr.attack_s,
                kr: kr_s,
                spread_c: fr.spread * if is_strings { 16.0 } else { 22.0 },
                scatter: fr.scatter,
                vib_c: fr.vibrato
                    * if is_strings {
                        24.0
                    } else if monks {
                        8.0
                    } else if ghost {
                        12.0
                    } else {
                        30.0
                    },
                vib_rate: fr.vib_rate,
                cluster: fr.cluster,
                motion: fr.motion,
                gate: s.gate,
                age: s.age,
                accent,
                artic: fr.artic,
                bright: (0.0, 0.0),
                jitter_c: if is_strings { 5.0 * fr.bow } else { 1.5 },
                scoop_c: if is_strings {
                    6.0 + 10.0 * fr.scatter
                } else {
                    12.0 + 40.0 * fr.scatter
                },
                dt,
                sr,
                is_strings,
            };
            if fr.choir > 0.0 || !s.choir.quiet() {
                let mut c = common(s.pitch + fr.choir_oct, choir_gain, false);
                // A soft voice is dark, a loud one bright (and an accent).
                c.bright = (
                    (1.2 + 2.2 * dy) * ghost_dark,
                    (2600.0 * dy * dy + 1200.0 * accent) * ghost_dark,
                );
                s.choir.control(&c, &mut s.rng);
            }
            if fr.strings > 0.0 || !s.strings.quiet() {
                let mut c = common(s.pitch + fr.str_oct, string_gain, true);
                let open = 1.0 + 3.0 * fr.ponti;
                c.bright = (
                    (1.6 + 4.0 * dy) * open,
                    (500.0 + 4000.0 * fr.str_tone) * dy.powf(1.5) * (1.0 + accent) * open,
                );
                s.strings.control(&c, &mut s.rng);
            }
            // ---- brass
            let br = &mut s.brass;
            if fr.brass > 0.0 || !br.quiet() {
                if s.gate && br.rising {
                    br.prog = (br.prog + dt / (fr.attack_s * 1.3).max(0.01)).min(1.0);
                    br.env = smooth(br.prog);
                } else {
                    br.rising = false;
                    br.env *= kr_s;
                    if br.env < 1e-5 {
                        br.env = 0.0;
                    }
                }
                let base = s.pitch + fr.brass_oct + self.bend;
                // A horn's lip scoop at the start.
                let scoop = -35.0 * (-s.age / 0.07).exp();
                let blare = br.env.powf(1.5)
                    * (0.25 + 0.75 * dy)
                    * (0.3 + 0.7 * fr.brass_tone)
                    * (0.6 + 0.4 * s.vel)
                    + 0.5 * accent * fr.brass_tone;
                let f0 = hz(base);
                br.c = svf_coefs(sr, (f0 * (1.0 + 14.0 * blare)).min(0.4 * sr), 1.1);
                for k in 0..NBR {
                    let cents = br.detune[k] * fr.spread * 9.0 + scoop;
                    let inc = (hz(base + cents * 0.01) / sr).min(0.45);
                    if br.inc[k] <= 0.0 {
                        br.inc[k] = inc;
                        br.dinc[k] = 0.0;
                    } else {
                        br.dinc[k] = (inc - br.inc[k]) / CTL as f32;
                    }
                }
                let g = br.env
                    * brass_gain
                    * vel_gain
                    * (0.6 + 0.6 * blare)
                    * ((0.45 - br.inc[0]) / 0.1).clamp(0.0, 1.0);
                br.damp = (g - br.amp) / CTL as f32;
            }
            if s.gate || s.level() > 0.0 {
                tex_target = tex_target.max(s.level());
                lowest = lowest.min(s.pitch);
            }
            if !s.gate && s.quiet() {
                s.active = false;
                s.choir.silence();
                s.strings.silence();
                s.brass = Brass::new();
            }
        }
        if lowest == f32::MAX {
            lowest = 48.0;
        }
        if fr.texture > 0.0 || !self.texture.quiet() {
            self.texture.control(&fr, tex_target, lowest, dt, sr);
        }
        // ---- the master darkness
        self.dark_on = fr.darkness > 0.0;
        if self.dark_on && fr.darkness != self.dark_key {
            self.dark_key = fr.darkness;
            self.dark_c = svf_coefs(sr, 20000.0 * (0.1f32).powf(fr.darkness), 1.2);
        }
    }

    // ---------------------------------------------------------- audio

    fn render(&mut self, n: usize, l: &mut [f32], r: &mut [f32]) {
        let fr = self.fr;
        // Noise only for a section that breathes or bows.
        let breathe = fr.breath > 0.0 || fr.choir_type == 4;
        for (i, (buf, rng)) in self
            .noise
            .iter_mut()
            .zip(self.noise_rng.iter_mut())
            .enumerate()
        {
            let need = if i < NB { breathe } else { fr.bow > 0.0 };
            if need {
                for x in buf[..n].iter_mut() {
                    *x = rng.bi();
                }
            } else if buf[0] != 0.0 {
                buf.fill(0.0);
            }
        }
        for b in 0..NB {
            self.choir_in[b][..n].fill(0.0);
            self.string_in[b][..n].fill(0.0);
            self.brass_in[b][..n].fill(0.0);
        }
        let (noise_c, noise_s) = self.noise.split_at(NB);
        let breath = 0.6 * fr.breath + if fr.choir_type == 4 { 0.35 } else { 0.0 };
        let throat = 0.9 * fr.throat.min(1.0);
        let bow = 0.5 * fr.bow;
        for (si, s) in self.slots.iter_mut().enumerate() {
            if !s.active {
                continue;
            }
            s.choir.render(
                &mut self.choir_in,
                noise_c,
                n,
                0.2 * breath,
                breath,
                throat,
                false,
            );
            s.strings.render(
                &mut self.string_in,
                noise_s,
                n,
                0.1 * bow,
                2.5 * bow,
                0.0,
                true,
            );
            let br = &mut s.brass;
            if br.amp != 0.0 || br.damp != 0.0 {
                let tmp = &mut self.brass_tmp;
                tmp[..n].fill(0.0);
                for k in 0..NBR {
                    let (mut p, mut inc, dinc) = (br.ph[k], br.inc[k], br.dinc[k]);
                    for t in tmp[..n].iter_mut() {
                        p += inc;
                        if p >= 1.0 {
                            p -= 1.0;
                        }
                        *t += 2.0 * p - 1.0 - blep(p, inc);
                        inc += dinc;
                    }
                    br.ph[k] = p;
                    br.inc[k] = inc;
                }
                let out = &mut self.brass_in[si % 2];
                for i in 0..n {
                    let (lo, _) = br.svf.tick(tmp[i], &br.c);
                    out[i] += soft(lo * 0.5) * 2.0 * br.amp;
                    br.amp += br.damp;
                }
                if br.env == 0.0 && br.amp.abs() < 1e-6 {
                    br.amp = 0.0;
                    br.damp = 0.0;
                }
            }
        }
        // ---- sections through their banks
        let [bl, br] = &mut self.bus;
        let (bl, br) = (&mut bl[..n], &mut br[..n]);
        let mut sq = [0.0f32; 5];
        for (sec, (banks, ins, pans)) in [
            (
                &mut self.choir_banks[..],
                &self.choir_in[..],
                &self.choir_pan[..],
            ),
            (
                &mut self.string_banks[..],
                &self.string_in[..],
                &self.string_pan[..],
            ),
            (
                &mut self.brass_banks[..],
                &self.brass_in[..2],
                &[-0.3, 0.3][..],
            ),
        ]
        .into_iter()
        .enumerate()
        {
            bl.fill(0.0);
            br.fill(0.0);
            let mut any = false;
            for (b, bank) in banks.iter_mut().enumerate() {
                let x = &ins[b][..n];
                if bank.quiet() && x.iter().all(|v| *v == 0.0) {
                    continue;
                }
                any = true;
                let p = pans[b] * if sec == 2 { fr.width } else { 1.0 };
                let (gl, gr) = pan_gains(p);
                bank.process(x, gl, gr, bl, br);
            }
            if any {
                for i in 0..n {
                    sq[sec] += bl[i] * bl[i] + br[i] * br[i];
                    l[i] += bl[i];
                    r[i] += br[i];
                }
            }
        }
        // ---- texture
        bl.fill(0.0);
        br.fill(0.0);
        self.texture.render(n, bl, br, self.sr);
        sq[3] = self.texture.level;
        if sq[3] > 0.0 {
            for i in 0..n {
                l[i] += bl[i];
                r[i] += br[i];
            }
        }
        // ---- darkness
        if self.dark_on {
            for i in 0..n {
                l[i] = self.dark[0].tick(l[i], &self.dark_c).0;
                r[i] = self.dark[1].tick(r[i], &self.dark_c).0;
            }
        } else {
            self.dark[0].reset();
            self.dark[1].reset();
        }
        for k in 0..4 {
            self.sq[k] += sq[k];
        }
    }

    /// Render a block.
    pub fn process(&mut self, values: &[f32], notes: &[Note], l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let fx = fx_params(values);
        let space = values[SPACE] * 0.01;
        let width = (values[WIDTH] * 0.01).clamp(0.0, 1.5);
        let out = db_to_gain(values[OUTPUT] + OUT_TRIM_DB);
        let dry = 1.0 - 0.4 * space;
        self.tail_s = (values[RELEASE] * 0.001) + Effects::tail_s(&fx) + 0.5;
        let mut ni = 0;
        let mut start = 0;
        let mut hall_sq = 0.0f32;
        while start < n {
            let len = (n - start).min(MAX_SLICE);
            let (sl, sr) = (&mut l[start..start + len], &mut r[start..start + len]);
            sl.fill(0.0);
            sr.fill(0.0);
            let mut pos = 0;
            while pos < len {
                while ni < notes.len() && (notes[ni].offset as usize) <= start + pos {
                    let nt = notes[ni];
                    if self.fr.attack_s == 0.0 {
                        // The first note ever: read the settings first.
                        self.control(values);
                    }
                    self.note(&nt);
                    ni += 1;
                }
                if self.ctl_left == 0 {
                    self.control(values);
                    self.ctl_left = CTL;
                }
                let next = notes
                    .get(ni)
                    .map(|x| (x.offset as usize).saturating_sub(start))
                    .unwrap_or(len)
                    .min(len);
                let seg = self
                    .ctl_left
                    .min(len - pos)
                    .min(next.saturating_sub(pos).max(1));
                self.render(seg, &mut sl[pos..pos + seg], &mut sr[pos..pos + seg]);
                pos += seg;
                self.ctl_left -= seg;
            }
            // The width is set by the seating; the effect's width stays 1
            // except below 100 %, where it narrows the whole picture too.
            let dry_sq: f32 = sl.iter().zip(sr.iter()).map(|(a, b)| a * a + b * b).sum();
            match self.fx.as_mut() {
                Some(f) => f.process(&fx, width.min(1.0), dry, out, sl, sr),
                None => {
                    for (a, b) in sl.iter_mut().zip(sr.iter_mut()) {
                        *a *= out;
                        *b *= out;
                    }
                }
            }
            let wet_sq: f32 = sl.iter().zip(sr.iter()).map(|(a, b)| a * a + b * b).sum();
            hall_sq += (wet_sq - dry_sq * out * out * dry * dry).max(0.0) * space.min(1.0);
            for (a, b) in sl.iter_mut().zip(sr.iter_mut()) {
                *a = ceiling(if a.is_finite() { *a } else { 0.0 }, 0.98, 0.85);
                *b = ceiling(if b.is_finite() { *b } else { 0.0 }, 0.98, 0.85);
            }
            start += len;
        }
        while ni < notes.len() {
            self.note(&notes[ni]);
            ni += 1;
        }
        self.sq[4] += hall_sq;
        // Section meters: a smoothed RMS each.
        let k = 1.0 - (-(n as f32) / (0.25 * self.sr)).exp();
        for c in 0..5 {
            let ms = self.sq[c] / (2 * n.max(1)) as f32;
            let cur = self.meters[c];
            self.meters[c] = (cur * cur + (ms - cur * cur) * k).max(0.0).sqrt();
            if self.meters[c] < 1e-6 {
                self.meters[c] = 0.0;
            }
            self.sq[c] = 0.0;
        }
    }
}

pub fn fx_params(v: &[f32]) -> FxParams {
    let p = |i: usize| (v[i] * 0.01).clamp(0.0, 1.5);
    FxParams {
        tape_drive: p(DRIVE).min(1.0),
        tape_mix: 1.0,
        tape_age: p(AGE).min(1.0),
        tape_wow: 0.6 * p(AGE).min(1.0),
        rv_size: p(ROOM).min(1.0),
        rv_decay_s: (v[DECAY] * 0.001).clamp(0.5, 40.0),
        rv_tone: p(SPACE_TONE).min(1.0),
        rv_mix: p(SPACE).min(1.0),
    }
}

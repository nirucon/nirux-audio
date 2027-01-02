//! A part: one of sixteen multitimbral players. Its MIDI (notes, pedal,
//! bend, the usual controllers), its voices and their layer, glide, the
//! LFO, its era stage (the DAC it plays through) and its insert (EQ and
//! drive), pan and level. The engine sums the parts and feeds the sends.
use crate::bank::VoiceDef;
use crate::era::{self, Stage};
use crate::params::*;
use crate::rom::Rom;
use crate::voice::{self, Mods, Patch, Voice, CTL};
use crate::voices::{USER_SAMPLE, VOICES};
use std::sync::Arc;

/// Voices per part (notes and their layers, releases included).
pub const POOL: usize = 24;

/// The patch of a part's own sample.
pub const USER_DEF: VoiceDef = {
    let mut d = VoiceDef::held("user", "USER SAMPLE", 0, crate::bank::Src::Synth, "");
    d.a = 2.0;
    d.d = 300.0;
    d.s = 1.0;
    d.r = 400.0;
    d.vel = 0.5;
    d.vel_f = 0.3;
    d.fkey = 0.0;
    d
};

/// A biquad shelf (RBJ).
#[derive(Clone, Copy, Default)]
pub struct Shelf {
    b: [f32; 3],
    a: [f32; 2],
    z: [[f32; 2]; 2],
    db: f32,
    on: bool,
}

impl Shelf {
    pub fn set(&mut self, sr: f32, hz: f32, db: f32, high: bool) {
        if (db - self.db).abs() < 1e-3 && self.on == (db.abs() > 0.01) {
            return;
        }
        self.db = db;
        self.on = db.abs() > 0.01;
        if !self.on {
            return;
        }
        let a = 10f32.powf(db / 40.0);
        let w = 2.0 * std::f32::consts::PI * hz / sr;
        let (s, c) = w.sin_cos();
        let alpha = s / 2.0 * (2.0f32).sqrt();
        let sq = 2.0 * a.sqrt() * alpha;
        let (b0, b1, b2, a0, a1, a2) = if high {
            (
                a * ((a + 1.0) + (a - 1.0) * c + sq),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
                a * ((a + 1.0) + (a - 1.0) * c - sq),
                (a + 1.0) - (a - 1.0) * c + sq,
                2.0 * ((a - 1.0) - (a + 1.0) * c),
                (a + 1.0) - (a - 1.0) * c - sq,
            )
        } else {
            (
                a * ((a + 1.0) - (a - 1.0) * c + sq),
                2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                a * ((a + 1.0) - (a - 1.0) * c - sq),
                (a + 1.0) + (a - 1.0) * c + sq,
                -2.0 * ((a - 1.0) + (a + 1.0) * c),
                (a + 1.0) + (a - 1.0) * c - sq,
            )
        };
        self.b = [b0 / a0, b1 / a0, b2 / a0];
        self.a = [a1 / a0, a2 / a0];
    }
    #[inline]
    pub fn tick(&mut self, ch: usize, x: f32) -> f32 {
        if !self.on {
            return x;
        }
        let z = &mut self.z[ch];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
    pub fn reset(&mut self) {
        self.z = [[0.0; 2]; 2];
    }
}

/// A part's MIDI state.
#[derive(Clone, Copy)]
pub struct Midi {
    pub bend: f32,
    pub wheel: f32,
    pub volume: f32,
    pub expression: f32,
    pub pan: f32,
    pub sustain: bool,
    pub rev: f32,
    pub cho: f32,
    pub pressure: f32,
}

impl Default for Midi {
    fn default() -> Self {
        Midi {
            bend: 0.0,
            wheel: 0.0,
            volume: 1.0,
            expression: 1.0,
            pan: 0.0,
            sustain: false,
            rev: 1.0,
            cho: 1.0,
            pressure: 0.0,
        }
    }
}

/// The part's values this block (from the parameters and the macros).
#[derive(Clone, Copy, Default)]
pub struct Setup {
    pub era: usize,
    pub voice: usize,
    pub layer: Option<usize>,
    pub layer_gain: f32,
    pub layer_tune: f32,
    pub shift: f32,
    pub mode: usize,
    pub porta_s: f32,
    pub level: f32,
    pub pan: f32,
    pub mute: bool,
    pub cutoff_oct: f32,
    pub reso: f32,
    pub attack: f32,
    pub decay: f32,
    pub release: f32,
    pub velocity: f32,
    pub lfo_hz: f32,
    pub vibrato: f32,
    pub tremolo: f32,
    pub lfo_delay_s: f32,
    pub eq_low: f32,
    pub eq_high: f32,
    pub drive: f32,
    pub key_lo: u8,
    pub key_hi: u8,
    pub bend_semis: f32,
    /// Motion: extra vibrato (cents).
    pub motion_vib: f32,
    pub noise: f32,
    pub era_drive: f32,
    pub age: f32,
}

impl Setup {
    pub fn read(v: &[f32], p: usize, darkness: f32, motion: f32, age: f32) -> Setup {
        let g = |row: usize| v[pp(p, row)];
        let voice = (g(P_VOICE).round() as usize).min(USER_SAMPLE);
        let layer = g(P_LAYER).round() as usize;
        let level_db = g(P_LEVEL);
        Setup {
            era: era::part_era(v, p),
            voice,
            layer: if layer == 0 {
                None
            } else {
                Some((layer - 1).min(USER_SAMPLE))
            },
            layer_gain: 10f32.powf(g(P_LAYER_LEVEL) / 20.0),
            layer_tune: g(P_LAYER_TUNE),
            shift: (g(P_OCTAVE).round() - 3.0) * 12.0
                + (g(P_TRANSPOSE).round() - 12.0)
                + g(P_FINE) * 0.01,
            mode: g(P_MODE) as usize,
            porta_s: g(P_PORTA) * 0.001,
            level: if level_db <= -59.9 {
                0.0
            } else {
                10f32.powf(level_db / 20.0)
            },
            pan: g(P_PAN) * 0.01,
            mute: g(P_MUTE) >= 0.5,
            // Darkness 25 % is neutral; all the way closes about 2.5
            // octaves, 0 % opens one.
            cutoff_oct: g(P_CUTOFF) * 0.04 - (darkness - 0.25) * 3.3,
            reso: g(P_RESO) * 0.01 * 0.6,
            attack: g(P_ATTACK) * 0.01,
            decay: g(P_DECAY) * 0.01,
            release: g(P_RELEASE) * 0.01,
            velocity: g(P_VELOCITY) * 0.01,
            lfo_hz: g(P_LFO_RATE),
            vibrato: g(P_VIBRATO),
            tremolo: g(P_TREMOLO) * 0.01,
            lfo_delay_s: g(P_LFO_DELAY) * 0.001,
            eq_low: g(P_EQ_LOW),
            eq_high: g(P_EQ_HIGH),
            drive: g(P_DRIVE) * 0.01,
            key_lo: g(P_KEY_LO).clamp(0.0, 127.0) as u8,
            key_hi: g(P_KEY_HI).clamp(0.0, 127.0) as u8,
            bend_semis: BEND_SEMIS[(v[BEND_RANGE] as usize).min(BEND_SEMIS.len() - 1)],
            motion_vib: (motion - 0.2).max(0.0) * 22.0,
            noise: v[ERA_NOISE] * 0.01,
            era_drive: v[ERA_DRIVE] * 0.01,
            age,
        }
    }
}

/// The voice definition for Voice value `v`.
pub fn def_of(v: usize) -> &'static VoiceDef {
    VOICES.get(v).unwrap_or(&USER_DEF)
}

/// The ROM slot for Voice value `v` of part `p` (user samples have a slot
/// per part after the factory voices).
pub fn slot_of(v: usize, p: usize) -> usize {
    if v >= USER_SAMPLE {
        USER_SAMPLE + p
    } else {
        v
    }
}

pub struct Part {
    pub index: usize,
    pub voices: [Voice; POOL],
    order: u64,
    pub midi: Midi,
    keys: [bool; 128],
    stack: [u8; 16],
    stack_len: usize,
    last_note: Option<f32>,
    lfo_a: f64,
    lfo_b: f64,
    stage: Stage,
    era_phase: f64,
    sr: f32,
    el: Vec<f32>,
    er: Vec<f32>,
    steps: Vec<bool>,
    vib: Vec<f32>,
    trem: Vec<f32>,
    pub out_l: Vec<f32>,
    pub out_r: Vec<f32>,
    eq_lo: Shelf,
    eq_hi: Shelf,
    gl: f32,
    gr: f32,
    /// The last block's peak (for the editor) and whether it sounded.
    pub peak: f32,
    pub sounding: bool,
    /// Notes played since the editor last looked (the LCD's activity).
    pub notes_played: u32,
}

impl Part {
    pub fn new(index: usize, sr: f32, max_block: usize) -> Part {
        let n = max_block.max(64);
        Part {
            index,
            voices: [Voice::default(); POOL],
            order: 0,
            midi: Midi::default(),
            keys: [false; 128],
            stack: [0; 16],
            stack_len: 0,
            last_note: None,
            lfo_a: 0.0,
            lfo_b: 0.0,
            stage: Stage::new(sr),
            era_phase: 1.0,
            sr,
            el: vec![0.0; n + 2],
            er: vec![0.0; n + 2],
            steps: vec![false; n],
            vib: vec![0.0; n / CTL + 2],
            trem: vec![1.0; n / CTL + 2],
            out_l: vec![0.0; n],
            out_r: vec![0.0; n],
            eq_lo: Shelf::default(),
            eq_hi: Shelf::default(),
            gl: 0.0,
            gr: 0.0,
            peak: 0.0,
            sounding: false,
            notes_played: 0,
        }
    }

    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            v.stage = voice::Stage::Off;
        }
        self.midi = Midi::default();
        self.keys = [false; 128];
        self.stack_len = 0;
        self.last_note = None;
        self.stage.reset();
        self.eq_lo.reset();
        self.eq_hi.reset();
        self.era_phase = 1.0;
        self.lfo_a = 0.0;
        self.lfo_b = 0.0;
        self.peak = 0.0;
        self.sounding = false;
    }

    pub fn busy(&self) -> bool {
        self.voices.iter().any(|v| v.active()) || !self.stage.quiet()
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active()).count()
    }

    fn free_voice(&mut self) -> usize {
        if let Some(i) = self.voices.iter().position(|v| !v.active()) {
            return i;
        }
        // The oldest releasing one, else the oldest.
        let pick = |rel: bool| {
            self.voices
                .iter()
                .enumerate()
                .filter(|(_, v)| !rel || v.releasing())
                .min_by_key(|(_, v)| v.order)
                .map(|(i, _)| i)
        };
        pick(true).or_else(|| pick(false)).unwrap_or(0)
    }

    fn patch(def: &VoiceDef, s: &Setup, one_shot_len: f32) -> Patch {
        let sc = |x: f32| 2f32.powf(x * 3.0);
        let (d_s, sus) = if def.looped {
            (def.d * 0.001 * sc(s.decay), def.s)
        } else if s.decay < 0.0 {
            // A struck sound shortened: the TVA dies away over part of
            // its natural length.
            (one_shot_len * 0.5 * sc(s.decay), 0.0)
        } else {
            (def.d * 0.001, def.s)
        };
        Patch {
            a_s: def.a * 0.001 * sc(s.attack),
            d_s,
            s: sus,
            r_s: def.r * 0.001 * sc(s.release),
            cutoff: def.cutoff,
            reso: def.reso,
            fenv: def.fenv,
            fdec_s: def.fdec * 0.001,
            fkey: def.fkey,
            vel: (def.vel + s.velocity * 0.6).clamp(0.0, 1.0),
            vel_f: def.vel_f * (1.0 + s.velocity).max(0.0),
            gain: 10f32.powf(def.trim / 20.0),
            vib_delay_s: s.lfo_delay_s.max(def.vib_delay * 0.001),
        }
    }

    /// Start voices for one note (the voice and its layer).
    #[allow(clippy::too_many_arguments)]
    fn start_note(
        &mut self,
        key: u8,
        vel: f32,
        s: &Setup,
        roms: &[Option<Arc<Rom>>],
        glide_from: Option<f32>,
        reuse: Option<usize>,
    ) {
        let note = key as f32 + s.shift;
        let vel127 = (vel * 127.0).round().clamp(1.0, 127.0) as u8;
        let mut legs: [(usize, f32, f32, bool); 2] =
            [(s.voice, 0.0, 1.0, false), (0, 0.0, 0.0, true)];
        let mut n = 1;
        if let Some(lv) = s.layer {
            legs[1] = (lv, s.layer_tune, s.layer_gain, true);
            n = 2;
        }
        let glide_s = s.porta_s;
        for (k, &(v, tune, gain, layer)) in legs.iter().enumerate().take(n) {
            let slot = slot_of(v, self.index);
            let Some(rom) = roms.get(slot).and_then(|r| r.as_ref()) else {
                continue;
            };
            let kk = (note + tune).round().clamp(0.0, 127.0) as u8;
            let Some(zone) = rom.zone(kk, vel127).copied() else {
                continue;
            };
            let def = def_of(v);
            let len_s = zone.len as f32 / zone.rate.max(1.0);
            let mut patch = Self::patch(def, s, len_s);
            patch.gain *= gain;
            // An own sample's pack may say its release (pack.toml).
            if let Some(r) = rom.release_s {
                patch.r_s = r * 2f32.powf(s.release * 3.0);
            }
            let idx = match (reuse, k) {
                (Some(i), 0) => i,
                _ => self.free_voice(),
            };
            let legato =
                reuse.is_some() && k == 0 && s.mode == MODE_LEGATO && self.voices[idx].active();
            self.order += 1;
            let order = self.order;
            let vo = &mut self.voices[idx];
            if legato {
                // Legato: the same voice glides on, no new attack.
                let old = vo.note + vo.glide;
                vo.note = note + tune;
                vo.key = key;
                vo.glide = old - vo.note;
            } else {
                vo.start(
                    key,
                    layer,
                    slot as u16,
                    zone,
                    note + tune,
                    vel,
                    patch,
                    order,
                );
                if let Some(f) = glide_from {
                    vo.glide = f + tune - vo.note;
                }
            }
            if vo.glide != 0.0 && glide_s > 0.0005 {
                vo.glide_step = -vo.glide / (glide_s * era::Stage::rate_of(s.era, self.sr));
            } else {
                vo.glide = 0.0;
                vo.glide_step = 0.0;
            }
        }
    }

    pub fn note_on(&mut self, key: u8, vel: f32, s: &Setup, roms: &[Option<Arc<Rom>>]) {
        if key < s.key_lo || key > s.key_hi {
            return;
        }
        self.notes_played = self.notes_played.wrapping_add(1);
        let glide_from = if s.porta_s > 0.0005 {
            self.last_note
        } else {
            None
        };
        self.keys[key as usize] = true;
        if s.mode == MODE_POLY {
            // The same key again: the old note releases.
            for v in self.voices.iter_mut() {
                if v.active() && v.key == key && !v.releasing() {
                    v.release();
                }
            }
            self.start_note(key, vel, s, roms, glide_from, None);
        } else {
            if self.stack_len < self.stack.len() {
                self.stack[self.stack_len] = key;
                self.stack_len += 1;
            }
            let main = self
                .voices
                .iter()
                .position(|v| v.active() && !v.layer && !v.releasing());
            // The layer voice of the old note ends; the main voice is
            // reused (legato glides it, mono starts it again).
            for v in self.voices.iter_mut() {
                if v.active() && !v.releasing() && (v.layer || s.mode == MODE_MONO) {
                    v.release();
                }
            }
            let reuse = if s.mode == MODE_LEGATO { main } else { None };
            self.start_note(key, vel, s, roms, glide_from, reuse);
        }
        self.last_note = Some(key as f32 + s.shift);
    }

    pub fn note_off(&mut self, key: u8, s: &Setup, roms: &[Option<Arc<Rom>>]) {
        self.keys[key as usize & 127] = false;
        if s.mode != MODE_POLY {
            if let Some(i) = self.stack[..self.stack_len].iter().position(|k| *k == key) {
                for j in i..self.stack_len - 1 {
                    self.stack[j] = self.stack[j + 1];
                }
                self.stack_len -= 1;
            }
            let sounding = self
                .voices
                .iter()
                .any(|v| v.active() && !v.releasing() && v.key == key);
            if sounding && self.stack_len > 0 {
                // Back to the key still held.
                let back = self.stack[self.stack_len - 1];
                let vel = self
                    .voices
                    .iter()
                    .find(|v| v.active() && v.key == key)
                    .map(|v| v.vel)
                    .unwrap_or(0.8);
                self.stack_len -= 1;
                self.note_on(back, vel, s, roms);
                return;
            }
        }
        for v in self.voices.iter_mut() {
            if v.active() && v.key == key && !v.releasing() {
                if self.midi.sustain {
                    v.held = true;
                } else {
                    v.release();
                }
            }
        }
    }

    pub fn sustain(&mut self, on: bool) {
        self.midi.sustain = on;
        if !on {
            for v in self.voices.iter_mut() {
                if v.held {
                    v.held = false;
                    v.release();
                }
            }
        }
    }

    pub fn all_off(&mut self, hard: bool) {
        self.stack_len = 0;
        self.keys = [false; 128];
        self.midi.sustain = false;
        for v in self.voices.iter_mut() {
            v.held = false;
            if hard {
                v.kill();
            } else {
                v.release();
            }
        }
    }

    /// Voices playing ROM slot `slot` stop at once (it is being taken away).
    pub fn drop_slot(&mut self, slot: usize) {
        for v in self.voices.iter_mut() {
            if v.active() && v.slot as usize == slot {
                v.stage = voice::Stage::Off;
            }
        }
    }

    /// Render `n` host samples into `out_l`, `out_r` (from 0).
    pub fn render(&mut self, n: usize, s: &Setup, roms: &[Option<Arc<Rom>>]) {
        let n = n.min(self.out_l.len());
        self.out_l[..n].fill(0.0);
        self.out_r[..n].fill(0.0);
        let any = self.voices.iter().any(|v| v.active());
        if !any && self.stage.quiet() {
            // Keep the era clock running so a new note lands the same.
            let er = Stage::rate_of(s.era, self.sr) as f64;
            let ratio = (er / self.sr as f64).min(1.0);
            era::plan(&mut self.era_phase, ratio, &mut self.steps[..n]);
            self.sounding = false;
            self.peak = 0.0;
            return;
        }
        let spec = era::SPECS[s.era.min(ERA_CLEAN)];
        let er = Stage::rate_of(s.era, self.sr);
        let ratio = (er as f64 / self.sr as f64).min(1.0);
        let m = era::plan(&mut self.era_phase, ratio, &mut self.steps[..n]).min(self.el.len());
        self.el[..m].fill(0.0);
        self.er[..m].fill(0.0);
        // LFOs per control step: the voice's own vibrato rate and the part's.
        let def = def_of(s.voice);
        let steps = m.div_ceil(CTL).min(self.vib.len());
        let wheel_vib = self.midi.wheel * 35.0 + self.midi.pressure * 20.0;
        let da = std::f64::consts::TAU * def.vib_hz as f64 * CTL as f64 / er as f64;
        let db = std::f64::consts::TAU * s.lfo_hz as f64 * CTL as f64 / er as f64;
        let vib_own = def.vib;
        let vib_part = s.vibrato + s.motion_vib + wheel_vib;
        for k in 0..steps {
            let a = self.lfo_a.sin() as f32;
            let b = self.lfo_b.sin() as f32;
            self.vib[k] = vib_own * a + vib_part * b;
            self.trem[k] = 1.0 - s.tremolo * 0.5 * (1.0 + b);
            // The last step of a short chunk moves only as far as its
            // samples: the LFOs run at their rate whatever the block size.
            let frac = ((m - k * CTL).min(CTL)) as f64 / CTL as f64;
            self.lfo_a = (self.lfo_a + da * frac) % std::f64::consts::TAU;
            self.lfo_b = (self.lfo_b + db * frac) % std::f64::consts::TAU;
        }
        let mods = Mods {
            pitch: self.midi.bend * s.bend_semis,
            amp: self.midi.volume * self.midi.expression,
            cutoff: s.cutoff_oct,
            reso: s.reso,
        };
        for vo in self.voices.iter_mut() {
            if !vo.active() {
                continue;
            }
            let rom = roms.get(vo.slot as usize).and_then(|r| r.as_deref());
            vo.render(
                rom,
                er,
                &spec,
                &mods,
                &self.vib[..steps],
                &self.trem[..steps],
                &mut self.el[..m],
                &mut self.er[..m],
            );
        }
        self.stage.set(s.era, s.noise, s.era_drive, s.age);
        self.stage.expand(
            &self.el[..m],
            &self.er[..m],
            &self.steps[..n],
            &mut self.out_l[..n],
            &mut self.out_r[..n],
        );
        // Insert: EQ, drive; then pan and level.
        self.eq_lo.set(self.sr, 150.0, s.eq_low, false);
        self.eq_hi.set(self.sr, 5000.0, s.eq_high, true);
        let drive = s.drive;
        let dg = 1.0 + drive * 9.0;
        let dmk = 1.0 / dg.powf(0.7);
        let pan = (s.pan + self.midi.pan).clamp(-1.0, 1.0);
        let th = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
        let lvl = if s.mute { 0.0 } else { s.level };
        let (tl, tr) = (
            th.cos() * lvl * std::f32::consts::SQRT_2,
            th.sin() * lvl * std::f32::consts::SQRT_2,
        );
        let k = 1.0 - (-1.0 / (0.01 * self.sr)).exp();
        let mut peak = 0.0f32;
        for i in 0..n {
            let mut a = self.eq_hi.tick(0, self.eq_lo.tick(0, self.out_l[i]));
            let mut b = self.eq_hi.tick(1, self.eq_lo.tick(1, self.out_r[i]));
            if drive > 0.001 {
                a = (a * dg).tanh() * dmk;
                b = (b * dg).tanh() * dmk;
            }
            self.gl += (tl - self.gl) * k;
            self.gr += (tr - self.gr) * k;
            a *= self.gl;
            b *= self.gr;
            peak = peak.max(a.abs()).max(b.abs());
            self.out_l[i] = a;
            self.out_r[i] = b;
        }
        self.peak = peak;
        self.sounding = peak > 1e-5;
    }
}

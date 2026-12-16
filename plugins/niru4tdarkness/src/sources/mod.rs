//! The sources a track plays (`params::SOURCES`).
//!
//! PLACEHOLDER: a plain polyphonic voice so the instrument sounds while the
//! real sources are built. The API below is the contract the track uses.
pub mod modal;

pub use crate::loader::SampleRef;

/// What a source needs for one slice: the track's settings with the mod
/// wheel and aftertouch applied, and where the song is.
#[derive(Clone, Copy, Debug)]
pub struct Play {
    pub source: usize,
    pub variant: usize,
    /// The four macros, 0..1.
    pub darkness: f32,
    pub motion: f32,
    pub length: f32,
    pub texture: f32,
    /// Envelope: seconds, and the sustain level 0..1.
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    /// Octave shift, fine tune (cents) and the pitch bend now (semitones).
    pub octave: i32,
    pub tune: f32,
    pub bend: f32,
    /// Voices (1 = mono), glide (seconds, 0 off), legato.
    pub poly: usize,
    pub glide: f32,
    pub legato: bool,
    /// Velocity sensitivity 0..1.
    pub velocity: f32,
    pub bpm: f64,
    /// Song position (quarter notes) at the slice's start.
    pub beats: f64,
    pub playing: bool,
    pub bar_beats: f64,
    pub seed: u32,
}

const MAXV: usize = 16;

#[derive(Clone, Copy, Default)]
struct V {
    key: u8,
    on: bool,
    gate: bool,
    phase: f32,
    freq: f32,
    env: f32,
    stage: u8,
    vel: f32,
    age: u32,
}

pub struct SourceBank {
    sr: f32,
    v: [V; MAXV],
    sample: SampleRef,
    age: u32,
}

impl SourceBank {
    pub fn new(sr: f32, _track: usize) -> Box<Self> {
        Box::new(SourceBank {
            sr,
            v: [V::default(); MAXV],
            sample: None,
            age: 0,
        })
    }
    pub fn reset(&mut self) {
        self.v = [V::default(); MAXV];
    }
    /// New Tape Loop audio (a file or a bounce); return the old one so
    /// it is freed off the audio thread.
    pub fn swap_sample(&mut self, s: SampleRef) -> SampleRef {
        std::mem::replace(&mut self.sample, s)
    }
    pub fn note_on(&mut self, p: &Play, key: u8, vel: f32) {
        let n = p.poly.clamp(1, MAXV);
        let slot = (0..n)
            .find(|&i| !self.v[i].on)
            .unwrap_or_else(|| (0..n).min_by_key(|&i| self.v[i].age).unwrap_or(0));
        self.age += 1;
        let k = key as f32 + 12.0 * p.octave as f32 + p.tune * 0.01;
        self.v[slot] = V {
            key,
            on: true,
            gate: true,
            phase: 0.0,
            freq: 440.0 * 2f32.powf((k - 69.0) / 12.0),
            env: 0.0,
            stage: 0,
            vel: 1.0 - p.velocity * (1.0 - vel),
            age: self.age,
        };
    }
    pub fn note_off(&mut self, _p: &Play, key: u8) {
        for v in self.v.iter_mut() {
            if v.on && v.gate && v.key == key {
                v.gate = false;
                v.stage = 2;
            }
        }
    }
    pub fn notes_off(&mut self) {
        for v in self.v.iter_mut() {
            v.gate = false;
            v.stage = 2;
        }
    }
    pub fn kill(&mut self) {
        self.reset();
    }
    pub fn idle(&self) -> bool {
        self.v.iter().all(|v| !v.on)
    }
    pub fn tail_s(&self, p: &Play) -> f32 {
        p.release * 2.0
    }
    pub fn render(&mut self, p: &Play, l: &mut [f32], r: &mut [f32]) {
        l.fill(0.0);
        r.fill(0.0);
        let sr = self.sr;
        let att = 1.0 / (p.attack.max(0.001) * sr);
        let rel = (-6.9 / (p.release.max(0.01) * sr)).exp();
        let bend = 2f32.powf(p.bend / 12.0);
        for v in self.v.iter_mut().filter(|v| v.on) {
            let w = v.freq * bend / sr;
            for i in 0..l.len() {
                match v.stage {
                    0 => {
                        v.env += att;
                        if v.env >= 1.0 {
                            v.env = 1.0;
                            v.stage = 1;
                        }
                    }
                    1 => {}
                    _ => {
                        v.env *= rel;
                    }
                }
                v.phase = (v.phase + w).fract();
                let s = (v.phase * std::f32::consts::TAU).sin() * 0.2 * v.env * v.vel;
                l[i] += s;
                r[i] += s;
            }
            if v.stage == 2 && v.env < 1e-5 {
                v.on = false;
            }
        }
    }
}

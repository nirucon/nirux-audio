//! One channel strip: a source (NIRUDRONE's drone engine, NIRUSOUNDSCAPES'
//! ensemble engine, the textures or a sample), how it is played (key range,
//! gate, latch or one-shot, sustain pedal), then the strip: low cut, filter,
//! drive, tape, tremor, pan, fader, mute and the two sends. Evolve wanders
//! the strip slowly with seeded walks.
//!
//! Sources on different engines crossfade: the old engine gets the
//! releases of its notes and rings out while the new one takes the held
//! keys. A muted channel releases its notes so it costs nothing, and plays
//! the held keys again when it comes back.
// The strip walks small parallel arrays by index.
#![allow(clippy::needless_range_loop)]
use crate::ambience::Ambience;
use crate::params::*;
use crate::sampler::Sampler;
use crate::texture::Texture;
use niruaudio::dsp::db_to_gain;
use niruaudio::dsp::oversample::Oversampler;
use niruaudio::engines::drone::dsp::{svf_coefs, Rng, Svf, Walk};
use niruaudio::engines::drone::engine::Engine as Drone;
use niruaudio::engines::drone::fx::{FxParams, Tape};
use niruaudio::engines::drone::params as dp;
use niruaudio::engines::ensemble::engine::Engine as Ensemble;
use niruaudio::engines::ensemble::params as ep;
use niruaudio::plugin::{Note, NoteKind, Transport};

/// The longest chunk the core hands a channel (samples).
/// Level matching (dB): every voice about as loud as a drone at the same
/// fader; textures a little lower, the sparse ones by their peaks.
const VOICE_TRIM: [[f32; 6]; SOURCES.len()] = [
    [-1.8, -1.2, -1.3, -2.0, -2.1, -1.8],
    [6.2, 11.0, 6.7, 7.6, 9.5, 6.5],
    [6.9, 9.1, 8.3, 0.0, 6.2, 9.9],
    [3.1, 6.0, 4.0, 2.0, 0.9, 2.9],
    [5.8, 7.0, 5.6, 2.8, 5.7, 4.7],
    [1.0, 1.0, -0.6, -0.4, -2.1, -1.6],
    [-8.2, -10.5, -7.4, -6.0, -19.0, -9.8],
    [0.0; 6],
    [0.0; 6],
    // Ambience (0.23): measured by `tests_023_amb::layers_are_level_matched`.
    [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
];

pub const CHUNK: usize = 64;
/// The drive over which the strip's shaper fades in (see `strip`).
const DRIVE_FADE: f32 = 0.01;
/// Room for every key going off and on again in one chunk (a source
/// change while all 128 sound): a dropped Off would leave a note stuck.
const MAX_NOTES: usize = 288;

/// Which engine a source runs on.
pub const ENG_DRONE: usize = 0;
pub const ENG_ENSEMBLE: usize = 1;
pub const ENG_TEXTURE: usize = 2;
pub const ENG_SAMPLE: usize = 3;
pub const ENG_INPUT: usize = 4;
pub const ENG_AMBIENCE: usize = 5;
const ENGINES: usize = 6;

pub fn engine_of(source: usize) -> usize {
    match source {
        SRC_DRONE | SRC_METAL | SRC_SUB => ENG_DRONE,
        SRC_CHOIR | SRC_STRINGS | SRC_BRASS => ENG_ENSEMBLE,
        SRC_TEXTURE => ENG_TEXTURE,
        SRC_INPUT => ENG_INPUT,
        SRC_AMBIENCE => ENG_AMBIENCE,
        _ => ENG_SAMPLE,
    }
}

/// An event for one channel, already through the key range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ev {
    On(u8, f32),
    Off(u8),
    Bend(f32),
    Wheel(f32),
    Pressure(f32),
    Sustain(bool),
    /// Panic and All Sound Off: the engines stop whatever they hold.
    AllOff,
    /// All Notes Off (CC 123): every note on the channel gets its note-off
    /// and ends with its normal release; latched and sustained notes too.
    NotesOff,
}

/// What the whole instrument tells every channel for a chunk.
pub struct ChCtx<'a> {
    pub transport: &'a Transport,
    /// Song position in quarter notes at the chunk's start.
    pub beats: f64,
    pub bpm: f64,
    pub seed: u32,
    /// Some channel is soloed.
    pub any_solo: bool,
    /// Master Darkness 0..1 (darkens the sources a little too).
    pub darkness: f32,
    /// Level of the core: 1, less while an old patch's tail fades away.
    pub fade: f32,
    /// The audio input after Input Gain and the gate (the Input source).
    pub input: (&'a [f32], &'a [f32]),
}

/// The Input source: the audio input through the channel, always or
/// (the Keyed voices) while a key is held.
struct InputSrc {
    env: f32,
    target: f32,
    att: f32,
    rel: f32,
    voice: usize,
}

impl InputSrc {
    fn idle(&self) -> bool {
        self.target == 0.0 && self.env < 1e-6
    }
}

#[derive(Clone, Copy)]
struct Smooth {
    v: f32,
}
impl Smooth {
    #[inline]
    fn to(&mut self, t: f32, k: f32) -> f32 {
        self.v += (t - self.v) * k;
        if (self.v - t).abs() < 1e-6 {
            self.v = t;
        }
        self.v
    }
}

pub struct Channel {
    sr: f32,
    pub idx: usize,
    pub drone: Box<Drone>,
    pub ens: Box<Ensemble>,
    pub tex: Box<Texture>,
    /// The ambience layers (0.23).
    pub amb: Box<Ambience>,
    pub smp: Box<Sampler>,
    dv: [f32; dp::COUNT],
    ev: [f32; ep::COUNT],
    /// The engine the source plays on now, and engines still ringing.
    pub eng: usize,
    ringing: [bool; ENGINES],
    quiet: [u32; ENGINES],
    inp: InputSrc,
    /// The FX slot.
    pub fx: Box<crate::fx::FxSlot>,
    /// The channel after its fader (Resample's source).
    pub tap_l: [f32; CHUNK],
    pub tap_r: [f32; CHUNK],
    pub source: usize,
    last_key: u8,
    /// Samples the FX slot may still ring after the source went quiet.
    fx_hold: u32,
    /// Keys physically down (after transposition by the source's octave is
    /// NOT applied: these are played keys).
    down: [bool; 128],
    /// Keys sounding in the current engine (played keys).
    pub(crate) sounding: [bool; 128],
    /// Keys a mute released, played again at the unmute.
    parked: [bool; 128],
    muted: bool,
    vel: [f32; 128],
    latched: bool,
    pub(crate) sustain: bool,
    /// One-shot releases: (key, samples left).
    shots: [(u8, u32); 16],
    pitch: i32,
    // Notes for the engines in this chunk.
    notes: [[Note; MAX_NOTES]; 2],
    nnotes: [usize; 2],
    wheel: f32,
    pressure: f32,
    bend: f32,
    // The strip.
    hp: [Svf; 2],
    lp: [Svf; 2],
    hp_c: [f32; 4],
    lp_c: [f32; 4],
    os: [Oversampler; 2],
    /// Whether the high- and low-pass were in the last chunk (None: no
    /// chunk yet). Both filters always run, so their state is current
    /// and a switch crossfades over one chunk instead of clicking.
    filt_on: Option<(bool, bool)>,
    /// The Drive shaper's blend (0 bypassed .. 1 fully in) at the end of
    /// the last chunk: it fades in over the first `DRIVE_FADE` of drive,
    /// so Evolve moving the drive off zero never switches it in at once.
    shape_w: f32,
    tape: Tape,
    cut: Smooth,
    low: Smooth,
    drive: Smooth,
    pan: Smooth,
    gain: Smooth,
    to_main: Smooth,
    to_own: Smooth,
    send_a: Smooth,
    send_b: Smooth,
    trem_ph: f64,
    walks: [Walk; 5],
    wrng: Rng,
    pub evolve: [f32; 5],
    /// Output level for the meters (RMS of the last chunks) and peak.
    pub meter: f32,
    pub peak: f32,
    /// Whether the channel was audible: the mute gain is at zero.
    silent: bool,
    src_l: [f32; CHUNK],
    src_r: [f32; CHUNK],
    tmp_l: [f32; CHUNK],
    tmp_r: [f32; CHUNK],
    pub own_l: [f32; CHUNK],
    pub own_r: [f32; CHUNK],
    /// RITUAL's fade gain over this chunk (start, end); 1, 1 leaves the
    /// strip as it was.
    pub ext: [f32; 2],
}

fn defaults<const N: usize>(t: &[niruaudio::param::ParamInfo; N]) -> [f32; N] {
    std::array::from_fn(|i| t[i].default)
}

/// The drone engine's defaults inside NIRUDAMB: as NIRUDRONE 2.0 had them
/// (no pad channel, the quick bend), so NIRUDAMB sounds as before.
fn drone_defaults() -> [f32; dp::COUNT] {
    let mut d = defaults(&dp::PARAMS);
    d[dp::PAD_CH] = 0.0;
    d[dp::BEND_GLIDE] = 0.0;
    d
}

impl Channel {
    pub fn new(sr: f32, idx: usize) -> Self {
        let mut wrng = Rng::new(0xc0 + idx as u32);
        let walks = std::array::from_fn(|_| Walk::new(&mut wrng));
        let mut os = [Oversampler::new(), Oversampler::new()];
        for o in os.iter_mut() {
            o.set_factor(2);
        }
        Channel {
            sr,
            idx,
            drone: Box::new(Drone::new_dry(sr)),
            ens: Box::new(Ensemble::new_dry(sr)),
            tex: Box::new(Texture::new(sr)),
            amb: Box::new(Ambience::new(sr)),
            smp: Box::new(Sampler::new(sr)),
            dv: drone_defaults(),
            ev: defaults(&ep::PARAMS),
            eng: ENG_DRONE,
            ringing: [false; ENGINES],
            quiet: [0; ENGINES],
            inp: InputSrc {
                env: 0.0,
                target: 0.0,
                att: 1.0,
                rel: 1.0,
                voice: 0,
            },
            fx: Box::new(crate::fx::FxSlot::new(sr, 0x7f00 + idx as u32 * 131)),
            tap_l: [0.0; CHUNK],
            tap_r: [0.0; CHUNK],
            source: usize::MAX,
            last_key: 48,
            fx_hold: 0,
            down: [false; 128],
            sounding: [false; 128],
            parked: [false; 128],
            muted: false,
            vel: [0.0; 128],
            latched: false,
            sustain: false,
            shots: [(0, 0); 16],
            pitch: 0,
            notes: [[Note {
                offset: 0,
                kind: NoteKind::AllOff { sound: true },
                channel: 0,
            }; MAX_NOTES]; 2],
            nnotes: [0; 2],
            wheel: 0.0,
            pressure: 0.0,
            bend: 0.0,
            hp: [Svf::default(); 2],
            lp: [Svf::default(); 2],
            hp_c: [0.0; 4],
            lp_c: [0.0; 4],
            os,
            filt_on: None,
            shape_w: 0.0,
            tape: Tape::new(sr),
            cut: Smooth { v: 18000.0 },
            low: Smooth { v: 20.0 },
            drive: Smooth { v: 0.0 },
            pan: Smooth { v: 0.0 },
            gain: Smooth { v: 0.0 },
            to_main: Smooth { v: 1.0 },
            to_own: Smooth { v: 0.0 },
            send_a: Smooth { v: 0.0 },
            send_b: Smooth { v: 0.0 },
            trem_ph: 0.0,
            walks,
            wrng,
            evolve: [0.5; 5],
            meter: 0.0,
            peak: 0.0,
            silent: true,
            src_l: [0.0; CHUNK],
            src_r: [0.0; CHUNK],
            tmp_l: [0.0; CHUNK],
            tmp_r: [0.0; CHUNK],
            own_l: [0.0; CHUNK],
            own_r: [0.0; CHUNK],
            ext: [1.0, 1.0],
        }
    }

    /// Back to silence, the seed's evolution from the top. No allocation.
    pub fn reset(&mut self, seed: u32) {
        self.drone.reset();
        self.ens.reset();
        self.tex.reset(seed.wrapping_add(self.idx as u32 * 7919));
        self.amb.reset(seed.wrapping_add(self.idx as u32 * 6151));
        self.smp.reset();
        self.fx.reset();
        self.fx_hold = 0;
        self.inp.env = 0.0;
        self.inp.target = 0.0;
        self.ringing = [false; ENGINES];
        self.quiet = [0; ENGINES];
        self.source = usize::MAX;
        self.down = [false; 128];
        self.sounding = [false; 128];
        self.parked = [false; 128];
        self.muted = false;
        self.latched = false;
        self.sustain = false;
        self.shots = [(0, 0); 16];
        self.wheel = 0.0;
        self.pressure = 0.0;
        self.bend = 0.0;
        for s in self.hp.iter_mut().chain(self.lp.iter_mut()) {
            s.reset();
        }
        for o in self.os.iter_mut() {
            o.reset();
        }
        self.filt_on = None;
        self.shape_w = 0.0;
        self.tape.restart();
        self.restart_life(seed);
        self.gain.v = 0.0;
        self.silent = true;
        self.meter = 0.0;
        self.peak = 0.0;
    }

    /// The evolution walks from the top for `seed`.
    pub fn restart_life(&mut self, seed: u32) {
        self.wrng = Rng::new(seed.wrapping_mul(0x9e37_79b9) ^ (0xc0 + self.idx as u32));
        for w in self.walks.iter_mut() {
            *w = Walk::new(&mut self.wrng);
        }
        self.trem_ph = 0.0;
    }

    /// Nothing sounds and nothing will until a note.
    pub fn idle(&self) -> bool {
        !self.ringing.iter().any(|r| *r) && self.silent && self.fx_hold == 0
    }

    /// Keys held (physically or latched) right now.
    pub fn held_count(&self) -> usize {
        self.sounding.iter().filter(|s| **s).count()
    }

    fn push(&mut self, slot: usize, offset: u32, kind: NoteKind) {
        if self.nnotes[slot] < MAX_NOTES {
            self.notes[slot][self.nnotes[slot]] = Note {
                offset,
                kind,
                channel: 0,
            };
            self.nnotes[slot] += 1;
        }
    }

    /// Start a played key in the current engine.
    fn start(&mut self, at: u32, key: u8, vel: f32) {
        // A key transposed off the keyboard does not play (clamped, two
        // keys would share a note and one off would leave the other on).
        if !(0..128).contains(&(key as i32 + self.pitch)) {
            return;
        }
        self.sounding[key as usize] = true;
        self.last_key = key;
        self.vel[key as usize] = vel;
        let k = (key as i32 + self.pitch).clamp(0, 127) as u8;
        self.ringing[self.eng] = true;
        self.quiet[self.eng] = 0;
        match self.eng {
            ENG_DRONE | ENG_ENSEMBLE => self.push(
                0,
                at,
                NoteKind::On {
                    key: k,
                    velocity: vel,
                },
            ),
            ENG_TEXTURE => self.push(
                0,
                at,
                NoteKind::On {
                    key: k,
                    velocity: vel,
                },
            ),
            _ => self.push(
                0,
                at,
                NoteKind::On {
                    key: k,
                    velocity: vel,
                },
            ),
        }
    }

    fn stop(&mut self, at: u32, key: u8) {
        if !self.sounding[key as usize] {
            return;
        }
        self.sounding[key as usize] = false;
        let k = (key as i32 + self.pitch).clamp(0, 127) as u8;
        self.push(
            0,
            at,
            NoteKind::Off {
                key: k,
                velocity: 0.0,
            },
        );
    }

    fn stop_all(&mut self, at: u32) {
        for k in 0..128u8 {
            if self.sounding[k as usize] {
                self.stop(at, k);
            }
        }
    }

    /// Release everything (a patch change hands the channel to its tail).
    pub fn release_all(&mut self) {
        self.down = [false; 128];
        self.parked = [false; 128];
        self.latched = false;
        self.sustain = false;
        self.nnotes = [0; 2];
        self.stop_all(0);
        self.dispatch_slot0();
    }

    fn event(&mut self, at: u32, e: Ev, play: usize, attack_s: f32, muted: bool) {
        match e {
            Ev::On(key, vel) => {
                let any_down = self.down.iter().any(|d| *d);
                self.down[key as usize] = true;
                if play == 1 && !any_down && self.latched {
                    // Latch: a new chord replaces the latched one; a key
                    // that was latched alone lets it go.
                    let again = self.sounding[key as usize]
                        && self.sounding.iter().filter(|s| **s).count() == 1;
                    self.stop_all(at);
                    self.latched = false;
                    if again {
                        return;
                    }
                }
                if muted {
                    // Remembered for the unmute.
                    self.vel[key as usize] = vel;
                    if play != 0 {
                        self.parked[key as usize] = play == 1;
                    }
                    return;
                }
                if self.sounding[key as usize] {
                    self.stop(at, key);
                }
                self.start(at, key, vel);
                if play == 1 {
                    self.latched = true;
                }
                if play == 2 {
                    let len = (attack_s * self.sr).max(1.0) as u32 + at;
                    if let Some(s) = self.shots.iter_mut().find(|s| s.1 == 0) {
                        *s = (key, len);
                    }
                }
            }
            Ev::Off(key) => {
                self.down[key as usize] = false;
                if muted && play == 0 && !self.sustain {
                    self.parked[key as usize] = false;
                }
                if play == 0 && !self.sustain {
                    self.stop(at, key);
                }
            }
            Ev::Sustain(on) => {
                self.sustain = on;
                if !on && play == 0 {
                    for k in 0..128u8 {
                        if self.sounding[k as usize] && !self.down[k as usize] {
                            self.stop(at, k);
                        }
                    }
                }
            }
            Ev::Bend(b) => {
                self.bend = b;
                self.push(0, at, NoteKind::Bend(b));
                if self.nnotes[1] < MAX_NOTES {
                    self.push(1, at, NoteKind::Bend(b));
                }
            }
            Ev::Wheel(w) => self.wheel = w,
            Ev::Pressure(p) => self.pressure = p,
            Ev::NotesOff => {
                self.down = [false; 128];
                self.parked = [false; 128];
                self.latched = false;
                self.sustain = false;
                self.stop_all(at);
            }
            Ev::AllOff => {
                self.down = [false; 128];
                self.parked = [false; 128];
                self.latched = false;
                self.stop_all(at);
                // And the engines themselves, the current one and any
                // still ringing, whatever they hold (a panic leaves
                // nothing on).
                self.push(0, at, NoteKind::AllOff { sound: true });
                self.push(1, at, NoteKind::AllOff { sound: true });
                if self.eng != ENG_TEXTURE {
                    self.tex.all_off();
                }
                if self.eng != ENG_AMBIENCE {
                    self.amb.all_off();
                }
                if self.eng != ENG_SAMPLE {
                    self.smp.all_off();
                }
                for s in self.shots.iter_mut() {
                    s.1 = 0;
                }
            }
        }
    }

    /// Hand the notes of slot 0 to texture or sampler engines, which take
    /// calls rather than note lists (drone and ensemble take the list in
    /// `render`). Used when a channel is released outside `process`.
    fn dispatch_slot0(&mut self) {
        let n = self.nnotes[0];
        for i in 0..n {
            let nt = self.notes[0][i];
            match self.eng {
                ENG_TEXTURE => match nt.kind {
                    NoteKind::On { key, velocity } => self.tex.note_on(key, velocity),
                    NoteKind::Off { key, .. } => self.tex.note_off(key),
                    _ => {}
                },
                ENG_SAMPLE => match nt.kind {
                    NoteKind::On { key, velocity } => self.smp.note_on(key, velocity),
                    NoteKind::Off { key, .. } => self.smp.note_off(key),
                    _ => {}
                },
                ENG_AMBIENCE => match nt.kind {
                    NoteKind::On { key, velocity } => self.amb.note_on(key, velocity),
                    NoteKind::Off { key, .. } => self.amb.note_off(key),
                    _ => {}
                },
                _ => {}
            }
        }
        if matches!(self.eng, ENG_DRONE | ENG_ENSEMBLE) {
            // The list is kept for the next render.
            return;
        }
        self.nnotes[0] = 0;
    }

    /// Fill the engine value arrays for the source.
    fn configure(&mut self, v: &[f32], darkness: f32, seed: u32) {
        let idx = self.idx;
        let c = |r: usize| v[ch(idx, r)];
        let src = (c(C_SOURCE) as usize).min(SOURCES.len() - 1);
        let voice = (c(C_VOICE) as usize).min(5);
        let chr = (c(C_CHARACTER) * 0.01).clamp(0.0, 1.0);
        let mot = (c(C_MOTION) * 0.01).clamp(0.0, 1.0);
        let att = c(C_ATTACK);
        let rel = c(C_RELEASE);
        let vel = c(C_VELOCITY);
        match engine_of(src) {
            ENG_DRONE => {
                let d = &mut self.dv;
                *d = drone_defaults();
                d[dp::ATTACK] = att.clamp(10.0, 30000.0);
                d[dp::RELEASE] = rel.clamp(50.0, 60000.0);
                d[dp::OCTAVE] = 2.0;
                d[dp::SEED] = ((seed + self.idx as u32 * 31) % 256) as f32;
                d[dp::SYNC] = 0.0;
                d[dp::EVENTS] = 0.0;
                d[dp::CUTOFF] = 18000.0;
                d[dp::RESONANCE] = 0.0;
                d[dp::DRIVE] = 0.0;
                d[dp::AGE] = 0.0;
                d[dp::SPACE] = 0.0;
                d[dp::OUTPUT] = 0.0;
                d[dp::WIDTH] = 100.0;
                d[dp::MOTION] = 15.0 + 65.0 * mot;
                d[dp::EVOLUTION] = 20.0 + 60.0 * mot;
                let dark = (88.0 - 60.0 * chr + 12.0 * darkness).clamp(0.0, 100.0);
                d[dp::DARKNESS] = dark;
                d[dp::DENSITY] = 25.0 + 60.0 * chr;
                d[dp::AIR_TUNE] = 40.0;
                match src {
                    SRC_DRONE => {
                        d[dp::HARMONIC] = 100.0;
                        d[dp::SUB] = 30.0;
                        d[dp::AIR] = 22.0;
                        d[dp::METAL] = 0.0;
                        d[dp::SPECTRUM] = voice.min(4) as f32;
                        if voice == 5 {
                            // Abyss: organum over a sub two octaves down,
                            // a breath of rusted metal.
                            d[dp::SPECTRUM] = 2.0;
                            d[dp::SUB] = 65.0;
                            d[dp::SUB_OCT] = 1.0;
                            d[dp::METAL] = 14.0;
                            d[dp::METAL_KIND] = 3.0;
                            d[dp::DARKNESS] = (dark + 10.0).min(100.0);
                        }
                    }
                    SRC_METAL => {
                        d[dp::HARMONIC] = 8.0;
                        d[dp::SUB] = 0.0;
                        d[dp::AIR] = 14.0;
                        d[dp::METAL] = 100.0;
                        d[dp::DENSITY] = 30.0 + 70.0 * chr;
                        d[dp::METAL_KIND] = voice.min(3) as f32;
                        if voice == 4 {
                            // Gong: bell partials over stretched overtones.
                            d[dp::METAL_KIND] = 1.0;
                            d[dp::SPECTRUM] = 3.0;
                            d[dp::HARMONIC] = 35.0;
                        } else if voice == 5 {
                            // Wire: a bowed plate with whistling tuned air.
                            d[dp::METAL_KIND] = 2.0;
                            d[dp::AIR] = 40.0;
                            d[dp::AIR_TUNE] = 100.0;
                        }
                    }
                    _ => {
                        // Sub and tremor.
                        d[dp::HARMONIC] = 22.0;
                        d[dp::SPECTRUM] = 1.0;
                        d[dp::DENSITY] = 0.0;
                        d[dp::SUB] = 100.0;
                        d[dp::SUB_OCT] = 0.0;
                        d[dp::AIR] = 0.0;
                        d[dp::METAL] = 0.0;
                        d[dp::DARKNESS] = 100.0;
                        match voice {
                            3 => {
                                d[dp::SUB_OCT] = 1.0;
                                d[dp::AIR] = 45.0;
                                d[dp::AIR_TUNE] = 0.0;
                            }
                            4 => {
                                d[dp::SPECTRUM] = 2.0;
                                d[dp::HARMONIC] = 70.0;
                                d[dp::DENSITY] = 25.0 + 40.0 * chr;
                                d[dp::DARKNESS] = dark;
                            }
                            5 => {
                                d[dp::HARMONIC] = 60.0;
                                d[dp::DENSITY] = 30.0 + 50.0 * chr;
                                d[dp::DARKNESS] = 60.0;
                            }
                            _ => {}
                        }
                    }
                }
            }
            ENG_ENSEMBLE => {
                let e = &mut self.ev;
                *e = defaults(&ep::PARAMS);
                e[ep::ATTACK] = att.clamp(5.0, 20000.0);
                e[ep::RELEASE] = rel.clamp(20.0, 30000.0);
                e[ep::VELOCITY] = vel;
                e[ep::WHEEL] = 0.0;
                e[ep::DYNAMICS] = 35.0 + 50.0 * chr;
                e[ep::ENSEMBLE] = 3.0;
                e[ep::SPREAD] = 25.0 + 40.0 * mot;
                e[ep::SCATTER] = 25.0 + 35.0 * mot;
                e[ep::VIBRATO] = 15.0 + 35.0 * mot;
                e[ep::MOTION] = 100.0 * mot;
                e[ep::CHOIR] = 0.0;
                e[ep::STRINGS] = 0.0;
                e[ep::BRASS] = 0.0;
                e[ep::TEXTURE] = 0.0;
                e[ep::SPACE] = 0.0;
                e[ep::DRIVE] = 0.0;
                e[ep::DARKNESS] = 25.0 * darkness;
                e[ep::AGE] = 0.0;
                e[ep::OUTPUT] = 0.0;
                e[ep::WIDTH] = 110.0;
                match src {
                    SRC_CHOIR => {
                        e[ep::CHOIR] = 100.0;
                        e[ep::CHOIR_TYPE] = voice.min(4) as f32;
                        e[ep::VOWEL] = 100.0 * chr;
                        e[ep::BREATH] = 15.0 + 30.0 * mot;
                        if voice == 5 {
                            e[ep::CHOIR_TYPE] = 3.0;
                            e[ep::THROAT] = 75.0;
                        }
                    }
                    SRC_STRINGS => {
                        e[ep::STRINGS] = 100.0;
                        e[ep::STR_TONE] = 100.0 * chr;
                        e[ep::BOW] = 15.0 + 30.0 * mot;
                        match voice {
                            1 => e[ep::ARTIC] = 2.0,
                            2 => e[ep::PONTI] = 70.0,
                            3 => {
                                e[ep::SECTION] = 1.0;
                                e[ep::STR_OCT] = 1.0;
                            }
                            4 => e[ep::CLUSTER] = 60.0,
                            5 => e[ep::ARTIC] = 1.0,
                            _ => {}
                        }
                    }
                    _ => {
                        e[ep::BRASS] = 100.0;
                        e[ep::BRASS_TONE] = 100.0 * chr;
                        e[ep::BRASS_OCT] = 1.0;
                        match voice {
                            1 => e[ep::BRASS_OCT] = 0.0,
                            2 => {
                                e[ep::BRASS_TONE] = 50.0 * chr;
                                e[ep::DARKNESS] = 60.0;
                            }
                            3 => e[ep::BRASS_TONE] = (100.0 * chr + 40.0).min(100.0),
                            4 => e[ep::CHORD] = 1.0,
                            5 => e[ep::ATTACK] = (att * 3.0).clamp(5.0, 20000.0),
                            _ => {}
                        }
                    }
                }
            }
            ENG_TEXTURE => {
                self.tex.set(voice, chr, mot, att * 0.001, rel * 0.001);
            }
            ENG_AMBIENCE => {
                self.amb.set(voice, chr, mot, att * 0.001, rel * 0.001);
            }
            ENG_INPUT => {
                let i = &mut self.inp;
                i.voice = voice;
                let keyed = voice >= 4;
                // Keyed: the keys open it with the channel's attack and
                // release; else a short glide in and out.
                let (a, r) = if keyed {
                    (att.max(2.0) * 0.001, rel.max(10.0) * 0.001)
                } else {
                    (0.02, 0.05)
                };
                i.att = 1.0 - (-1.0 / (a * self.sr)).exp();
                i.rel = 1.0 - (-1.0 / (r * self.sr)).exp();
            }
            _ => {
                self.smp
                    .set(voice, chr, mot, att * 0.001, rel * 0.001, self.bend * 2.0);
                self.smp.stretch = v[cx(idx, CX_STRETCH)].max(1.0);
            }
        }
    }

    /// Render one chunk (at most `CHUNK` samples). Adds the channel's
    /// main-mix share to `main`, its sends to `sa` and `sb`, and leaves its
    /// own output in `own_l`/`own_r`.
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        v: &[f32],
        events: &[(u32, Ev)],
        cx: &ChCtx,
        main: (&mut [f32], &mut [f32]),
        sa: (&mut [f32], &mut [f32]),
        sb: (&mut [f32], &mut [f32]),
    ) {
        let n = main.0.len().min(CHUNK);
        let idx = self.idx;
        let c = |r: usize| v[ch(idx, r)];
        let src = (c(C_SOURCE) as usize).min(SOURCES.len() - 1);
        let play = (c(C_PLAY) as usize).min(2);
        let pitch = c(C_PITCH).round() as i32 - 24;
        let mute = c(C_MUTE) > 0.5 || (cx.any_solo && c(C_SOLO) < 0.5);
        let attack_s = c(C_ATTACK) * 0.001;
        // A new source or pitch: release in the old engine, play the held
        // keys in the new one.
        let new_eng = engine_of(src);
        if src != self.source || pitch != self.pitch {
            let old_eng = self.eng;
            let first = self.source == usize::MAX;
            let prev = self.sounding;
            self.stop_all(0);
            // The releases go to the old engine's slot. Within one engine
            // (a new pitch, or drone to metal) they stay in slot 0: slot 1
            // is only played by an engine no longer in use, so the
            // note-offs were lost there and the old notes hung (0.24).
            if first || old_eng != new_eng {
                if !first {
                    self.flush_to(old_eng, 1);
                }
                self.nnotes[0] = 0;
            }
            self.source = src;
            self.pitch = pitch;
            self.eng = new_eng;
            self.configure(v, cx.darkness, cx.seed);
            if !mute {
                for k in 0..128u8 {
                    if prev[k as usize] {
                        let vel = self.vel[k as usize];
                        self.start(0, k, vel);
                    }
                }
            } else {
                for k in 0..128 {
                    self.parked[k] |= prev[k];
                }
            }
        } else {
            self.configure(v, cx.darkness, cx.seed);
        }
        // Mute releases what sounds (and remembers it); the unmute plays
        // the held and remembered keys again.
        if mute && !self.muted {
            for k in 0..128 {
                self.parked[k] |= self.sounding[k];
            }
            self.stop_all(0);
        }
        if !mute && self.muted {
            for k in 0..128u8 {
                if (self.down[k as usize] || self.parked[k as usize]) && !self.sounding[k as usize]
                {
                    let vel = self.vel[k as usize];
                    self.start(0, k, vel);
                }
            }
            self.parked = [false; 128];
        }
        self.muted = mute;
        // Velocity sensitivity.
        let vs = (c(C_VELOCITY) * 0.01).clamp(0.0, 1.0);
        for &(at, e) in events {
            let e = match e {
                Ev::On(k, vel) => Ev::On(k, 1.0 - vs + vs * vel),
                other => other,
            };
            self.event(at, e, play, attack_s, mute);
        }
        // One-shots end after their attack.
        for i in 0..self.shots.len() {
            let (k, left) = self.shots[i];
            if left == 0 {
                continue;
            }
            if left as usize <= n {
                self.shots[i].1 = 0;
                self.stop(left.saturating_sub(1).min(n as u32 - 1), k);
            } else {
                self.shots[i].1 = left - n as u32;
            }
        }
        // Render the engines.
        self.src_l[..n].fill(0.0);
        self.src_r[..n].fill(0.0);
        for e in 0..ENGINES {
            let cur = e == self.eng;
            if e == ENG_INPUT {
                let keyed = self.inp.voice >= 4;
                let on = cur && (!keyed || self.sounding.iter().any(|s| *s));
                self.inp.target = if on { 1.0 } else { 0.0 };
                if on {
                    self.ringing[e] = true;
                }
            }
            if !cur && !self.ringing[e] {
                continue;
            }
            let slot = if cur { 0 } else { 1 };
            if e == ENG_INPUT {
                self.render_input(cx.input, n);
            } else {
                self.render_engine(e, slot, cx.transport, n);
            }
            // An engine that stopped sounding is skipped from then on.
            let loud = self.tmp_l[..n]
                .iter()
                .chain(self.tmp_r[..n].iter())
                .fold(0.0f32, |m, x| m.max(x.abs()));
            let busy = cur && self.sounding.iter().any(|s| *s);
            if loud < 1e-5 && !busy && self.engine_idle(e) {
                self.quiet[e] += n as u32;
                if self.quiet[e] as f32 > 0.25 * self.sr {
                    self.ringing[e] = false;
                }
            } else {
                self.quiet[e] = 0;
                self.ringing[e] = true;
            }
            for i in 0..n {
                self.src_l[i] += self.tmp_l[i];
                self.src_r[i] += self.tmp_r[i];
            }
        }
        self.nnotes = [0; 2];
        self.strip(v, cx, n, mute, main, sa, sb);
    }

    /// Move the note list of slot 0 to the old engine's slot `to`.
    fn flush_to(&mut self, old: usize, to: usize) {
        let n = self.nnotes[0];
        match old {
            ENG_TEXTURE => {
                for i in 0..n {
                    if let NoteKind::Off { key, .. } = self.notes[0][i].kind {
                        self.tex.note_off(key);
                    }
                }
            }
            ENG_SAMPLE => {
                for i in 0..n {
                    if let NoteKind::Off { key, .. } = self.notes[0][i].kind {
                        self.smp.note_off(key);
                    }
                }
            }
            ENG_AMBIENCE => {
                for i in 0..n {
                    if let NoteKind::Off { key, .. } = self.notes[0][i].kind {
                        self.amb.note_off(key);
                    }
                }
            }
            _ => {
                for i in 0..n {
                    let nt = self.notes[0][i];
                    self.push(to, nt.offset, nt.kind);
                }
            }
        }
        self.nnotes[0] = 0;
    }

    fn engine_idle(&self, e: usize) -> bool {
        match e {
            ENG_DRONE => self.drone.idle(),
            ENG_ENSEMBLE => self.ens.sounding() == 0,
            ENG_TEXTURE => self.tex.idle(),
            ENG_INPUT => self.inp.idle(),
            ENG_AMBIENCE => self.amb.idle(),
            _ => self.smp.idle(),
        }
    }

    /// The Input source into `tmp`.
    fn render_input(&mut self, input: (&[f32], &[f32]), n: usize) {
        let (il, ir) = input;
        let i = &mut self.inp;
        for k in 0..n {
            let a = il.get(k).copied().unwrap_or(0.0);
            let b = ir.get(k).copied().unwrap_or(0.0);
            let (a, b) = match i.voice {
                1 | 5 => {
                    let m = 0.5 * (a + b);
                    (m, m)
                }
                2 => (a, a),
                3 => (b, b),
                _ => (a, b),
            };
            let c = if i.target > i.env { i.att } else { i.rel };
            i.env += (i.target - i.env) * c;
            self.tmp_l[k] = a * i.env;
            self.tmp_r[k] = b * i.env;
        }
        if i.target == 0.0 && i.env < 1e-6 {
            i.env = 0.0;
        }
    }

    /// The frequency of the lowest key sounding on the channel (or the
    /// last one played), for the FX that are tuned.
    fn key_hz(&self) -> f32 {
        let k = self
            .sounding
            .iter()
            .position(|s| *s)
            .map(|k| k as i32)
            .unwrap_or(self.last_key as i32)
            + self.pitch;
        440.0 * ((k as f32 - 69.0) / 12.0).exp2()
    }

    fn render_engine(&mut self, e: usize, slot: usize, t: &Transport, n: usize) {
        let notes = &self.notes[slot][..self.nnotes[slot]];
        let (l, r) = (&mut self.tmp_l[..n], &mut self.tmp_r[..n]);
        match e {
            ENG_DRONE => self.drone.process(&self.dv, t, notes, l, r),
            ENG_ENSEMBLE => self.ens.process(&self.ev, notes, l, r),
            ENG_TEXTURE => {
                l.fill(0.0);
                r.fill(0.0);
                let mut pos = 0usize;
                for nt in notes {
                    let at = (nt.offset as usize).min(n);
                    if at > pos {
                        self.tex.render(1.0, &mut l[pos..at], &mut r[pos..at]);
                        pos = at;
                    }
                    match nt.kind {
                        NoteKind::On { key, velocity } => self.tex.note_on(key, velocity),
                        NoteKind::Off { key, .. } => self.tex.note_off(key),
                        NoteKind::AllOff { .. } => self.tex.all_off(),
                        _ => {}
                    }
                }
                if pos < n {
                    self.tex.render(1.0, &mut l[pos..], &mut r[pos..]);
                }
            }
            ENG_AMBIENCE => {
                l.fill(0.0);
                r.fill(0.0);
                let mut pos = 0usize;
                for nt in notes {
                    let at = (nt.offset as usize).min(n);
                    if at > pos {
                        self.amb.render(1.0, &mut l[pos..at], &mut r[pos..at]);
                        pos = at;
                    }
                    match nt.kind {
                        NoteKind::On { key, velocity } => self.amb.note_on(key, velocity),
                        NoteKind::Off { key, .. } => self.amb.note_off(key),
                        NoteKind::AllOff { .. } => self.amb.all_off(),
                        _ => {}
                    }
                }
                if pos < n {
                    self.amb.render(1.0, &mut l[pos..], &mut r[pos..]);
                }
            }
            _ => {
                l.fill(0.0);
                r.fill(0.0);
                let mut pos = 0usize;
                for nt in notes {
                    let at = (nt.offset as usize).min(n);
                    if at > pos {
                        self.smp.render(1.0, &mut l[pos..at], &mut r[pos..at]);
                        pos = at;
                    }
                    match nt.kind {
                        NoteKind::On { key, velocity } => self.smp.note_on(key, velocity),
                        NoteKind::Off { key, .. } => self.smp.note_off(key),
                        NoteKind::AllOff { .. } => self.smp.all_off(),
                        _ => {}
                    }
                }
                if pos < n {
                    self.smp.render(1.0, &mut l[pos..], &mut r[pos..]);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn strip(
        &mut self,
        v: &[f32],
        cx: &ChCtx,
        n: usize,
        mute: bool,
        main: (&mut [f32], &mut [f32]),
        sa: (&mut [f32], &mut [f32]),
        sb: (&mut [f32], &mut [f32]),
    ) {
        let idx = self.idx;
        let c = |r: usize| v[ch(idx, r)];
        let sr = self.sr;
        let dt = n as f32 / sr;
        // Evolve: five slow walks (filter, level, pan, drive, tremor).
        let evo = (c(C_EVOLVE) * 0.01).clamp(0.0, 1.0) + 0.5 * self.wheel * c(C_WHEEL) * 0.01;
        let evo = evo.min(1.0);
        let period = 40.0 - 30.0 * evo;
        for i in 0..5 {
            self.evolve[i] =
                self.walks[i].step(&mut self.wrng, dt, period * (0.7 + 0.15 * i as f32));
        }
        let wb = |i: usize| (self.evolve[i] - 0.5) * 2.0 * evo;
        let wheel = self.wheel * c(C_WHEEL) * 0.01;
        let press = self.pressure * c(C_WHEEL) * 0.01;
        // Filter: Evolve moves it up to 1.5 octaves, the wheel opens it up
        // to 3, aftertouch 1.
        let base = c(C_CUTOFF);
        let open = base >= 17999.0;
        let oct = 1.5 * wb(0) + 3.0 * wheel + press;
        let cut_t = (base * oct.exp2()).clamp(30.0, 19000.0);
        let k = 1.0 - (-dt / 0.03).exp();
        let cut = self
            .cut
            .to(if open && oct >= 0.0 { 19000.0 } else { cut_t }, k);
        self.lp_c = svf_coefs(sr, cut, 1.2 - 0.6 * (c(C_CHARACTER) * 0.01) * 0.3);
        let low = self.low.to(c(C_LOWCUT), k);
        self.hp_c = svf_coefs(sr, low, 1.4);
        let drive = self
            .drive
            .to((c(C_DRIVE) * 0.01 + 0.15 * wb(3).max(0.0)).min(1.0), k);
        let tape = FxParams {
            tape_drive: (c(C_TAPE) * 0.01).clamp(0.0, 1.0),
            tape_mix: 1.0,
            ..FxParams::default()
        };
        let pan_t = (c(C_PAN) * 0.01 + 0.35 * wb(2)).clamp(-1.0, 1.0);
        let pan = self.pan.to(pan_t, k);
        let trim =
            VOICE_TRIM[(c(C_SOURCE) as usize).min(SOURCES.len() - 1)][(c(C_VOICE) as usize).min(5)];
        let level_db = c(C_LEVEL) + trim + 3.0 * wb(1) + 3.0 * press;
        let level = if c(C_LEVEL) <= -59.9 {
            0.0
        } else {
            db_to_gain(level_db)
        };
        let g_t = if mute { 0.0 } else { level * cx.fade };
        let gk = 1.0 - (-dt / 0.02).exp();
        let g0 = self.gain.v;
        let g1 = self.gain.to(g_t, gk);
        let sa0 = self.send_a.v;
        let sa1 = self.send_a.to(c(C_SEND_A) * 0.01, gk);
        let sb0 = self.send_b.v;
        let sb1 = self.send_b.to(c(C_SEND_B) * 0.01, gk);
        self.silent = g1 < 1e-6 && g0 < 1e-6;
        // Tremor (the Sub source's voices 2 and 3): amplitude modulation.
        let src = self.source;
        let voice = (c(C_VOICE) as usize).min(5);
        let (trem_depth, trem_hz) = if src == SRC_SUB && (voice == 1 || voice == 2) {
            let chr = c(C_CHARACTER) * 0.01;
            if voice == 2 {
                // Pulse: in eighths of the tempo.
                (0.85, (cx.bpm / 30.0) as f32)
            } else {
                (0.35 + 0.5 * chr, 2.0 + 6.0 * chr)
            }
        } else {
            (0.0, 0.0)
        };
        // The shaper is not the identity even at the lowest drive, so it
        // fades in with the drive instead of switching in (that switch was
        // a one-sample tick whenever Evolve lifted the drive off zero).
        let drive_on = drive > 0.0;
        let shape_w0 = self.shape_w;
        let x = (drive / DRIVE_FADE).min(1.0);
        let shape_w1 = if drive_on {
            x * x * (3.0 - 2.0 * x)
        } else {
            0.0
        };
        self.shape_w = shape_w1;
        if drive_on && shape_w0 == 0.0 {
            // Its state is from the last time it ran: start it clean.
            for o in self.os.iter_mut() {
                o.reset();
            }
        }
        let hp_on = low > 20.5;
        let lp_on = cut < 18900.0;
        let (hp_was, lp_was) = self.filt_on.unwrap_or((hp_on, lp_on));
        self.filt_on = Some((hp_on, lp_on));
        let pre = 1.0 + 30.0 * drive * drive;
        let post = 1.0 / (1.0 + 4.0 * drive);
        let (pl, pr) = {
            let a = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
            (
                a.cos() * std::f32::consts::SQRT_2,
                a.sin() * std::f32::consts::SQRT_2,
            )
        };
        // Output routing glides (20 ms) so a switch never clicks.
        let out_mode = (c(C_OUT) as usize).min(2);
        let m0 = self.to_main.v;
        let m1 = self.to_main.to(if out_mode == 2 { 0.0 } else { 1.0 }, gk);
        let o0 = self.to_own.v;
        let o1 = self.to_own.to(if out_mode == 0 { 0.0 } else { 1.0 }, gk);
        let mut sq = 0.0f32;
        let mut pk = 0.0f32;
        let inv_n = 1.0 / n as f32;
        // How much of a filter is in at sample `i` (a switch fades over
        // the chunk).
        let blend = |was: bool, on: bool, i: usize| -> f32 {
            match (was, on) {
                (true, true) => 1.0,
                (false, false) => 0.0,
                (false, true) => (i as f32 + 1.0) * inv_n,
                (true, false) => 1.0 - (i as f32 + 1.0) * inv_n,
            }
        };
        for i in 0..n {
            let (mut a, mut b) = (self.src_l[i], self.src_r[i]);
            // High-pass: the input minus its low-pass.
            let (ha, hb) = (
                a - self.hp[0].tick(a, &self.hp_c).0,
                b - self.hp[1].tick(b, &self.hp_c).0,
            );
            let w = blend(hp_was, hp_on, i);
            if w >= 1.0 {
                (a, b) = (ha, hb);
            } else if w > 0.0 {
                (a, b) = (a + (ha - a) * w, b + (hb - b) * w);
            }
            let (la, lb) = (
                self.lp[0].tick(a, &self.lp_c).0,
                self.lp[1].tick(b, &self.lp_c).0,
            );
            let w = blend(lp_was, lp_on, i);
            if w >= 1.0 {
                (a, b) = (la, lb);
            } else if w > 0.0 {
                (a, b) = (a + (la - a) * w, b + (lb - b) * w);
            }
            if drive_on {
                let f = |x: f32| {
                    // Asymmetric: warm at first, then folding harder.
                    let y = x + 0.15 * x * x;
                    y / (1.0 + y.abs())
                };
                let sa = self.os[0].process(a * pre, f) * post * (1.0 + 2.0 * drive);
                let sb = self.os[1].process(b * pre, f) * post * (1.0 + 2.0 * drive);
                if shape_w0 >= 1.0 && shape_w1 >= 1.0 {
                    (a, b) = (sa, sb);
                } else {
                    let w = shape_w0 + (shape_w1 - shape_w0) * (i as f32 + 1.0) * inv_n;
                    (a, b) = (a + (sa - a) * w, b + (sb - b) * w);
                }
            }
            self.tmp_l[i] = a;
            self.tmp_r[i] = b;
        }
        self.tape
            .process(&tape, &mut self.tmp_l[..n], &mut self.tmp_r[..n]);
        // The FX slot.
        let fx = v[crate::params::cx(idx, CX_FX)] as usize;
        if fx != FX_OFF || !self.fx.off() {
            let loud = self.tmp_l[..n]
                .iter()
                .chain(self.tmp_r[..n].iter())
                .any(|x| x.abs() > 1e-5);
            if loud {
                self.fx_hold = ((self.fx.tail() + 0.1) * sr) as u32;
            } else {
                self.fx_hold = self.fx_hold.saturating_sub(n as u32);
            }
            let hz = self.key_hz();
            self.fx.process(
                fx,
                v[crate::params::cx(idx, CX_AMOUNT)] * 0.01,
                v[crate::params::cx(idx, CX_COLOR)] * 0.01,
                v[crate::params::cx(idx, CX_FX_MIX)] * 0.01,
                hz,
                cx.darkness,
                &mut self.tmp_l[..n],
                &mut self.tmp_r[..n],
            );
        } else {
            self.fx_hold = 0;
        }
        let step = 1.0 / n as f32;
        let [e0, e1] = self.ext;
        self.ext[0] = e1;
        for i in 0..n {
            let t = (i as f32 + 1.0) * step;
            let g = (g0 + (g1 - g0) * t) * (e0 + (e1 - e0) * t);
            let mut a = self.tmp_l[i] * pl * g;
            let mut b = self.tmp_r[i] * pr * g;
            if trem_depth > 0.0 {
                self.trem_ph += (trem_hz / sr) as f64;
                if self.trem_ph >= 1.0 {
                    self.trem_ph -= 1.0;
                }
                let s = 0.5 + 0.5 * (std::f64::consts::TAU * self.trem_ph).sin() as f32;
                let m = 1.0 - trem_depth * s;
                a *= m;
                b *= m;
            }
            self.tap_l[i] = a;
            self.tap_r[i] = b;
            let gm = m0 + (m1 - m0) * t;
            let go = o0 + (o1 - o0) * t;
            self.own_l[i] = a * go;
            self.own_r[i] = b * go;
            main.0[i] += a * gm;
            main.1[i] += b * gm;
            let ga = sa0 + (sa1 - sa0) * t;
            let gb = sb0 + (sb1 - sb0) * t;
            sa.0[i] += a * ga;
            sa.1[i] += b * ga;
            sb.0[i] += a * gb;
            sb.1[i] += b * gb;
            sq += a * a + b * b;
            pk = pk.max(a.abs()).max(b.abs());
        }
        let ms = sq / (2 * n.max(1)) as f32;
        let mk = 1.0 - (-dt / 0.3).exp();
        self.meter = (self.meter * self.meter + (ms - self.meter * self.meter) * mk)
            .max(0.0)
            .sqrt();
        self.peak = self.peak.max(pk);
    }
}

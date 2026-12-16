//! The sources a track plays (`params::SOURCES`), on the shared engines.
//!
//! | Source | Engine |
//! | --- | --- |
//! | Abyss, Wavetable | the synth (`engines::synth`), its own ADSR |
//! | Choir, Strings, Muted Brass | the ensemble (`engines::ensemble`, dry) |
//! | Felt Piano, Vibraphone | the keys (`engines::keys`, modelled only) |
//! | Bowed Metal, Upright Bass | the modal engine (`modal`) |
//! | Tape Loop | the tape player here (`tape`) and the shared stretcher |
//! | Atmosphere | the ambience layers (`engines::ambience`) |
//!
//! Every engine kind is allocated twice per track in `new` (a unit pair).
//! A new source or variant goes to the other unit of its kind (or the
//! first free one): the old unit gets its notes released and rings out
//! with the settings it had while the held keys start in the new one, so
//! a switch (by hand, automation or snapshot) crossfades and never clicks.
//!
//! The macros reach every engine (`voicing`): Darkness darker, lower and
//! more filtered; Motion slow movement, vibrato and drift; Length the
//! decay and release ring (and grain or loop length on tape); Texture
//! breath, bow, noise and wear. The envelope goes into the engine's own
//! envelope where it has one; the unit's gate adds what is missing
//! (decay and sustain everywhere, a swell for the pianos), so Attack and
//! Release always work. Levels are matched per source and variant
//! (`TRIM_DB`, measured by `tests::sources_are_level_matched`).
//!
//! Nothing allocates after `new`; the audio thread only moves numbers.
pub use crate::loader::SampleRef;

pub mod modal;
mod tape;
#[cfg(test)]
mod tests;
mod voicing;

use crate::params::*;
use modal::Modal;
use niruaudio::engines::ambience::Ambience;
use niruaudio::engines::drone::dsp::{svf_coefs, Svf};
use niruaudio::engines::ensemble::engine::Engine as Ensemble;
use niruaudio::engines::ensemble::params as ep;
use niruaudio::engines::keys::engine::Engine as Keys;
use niruaudio::engines::keys::params as kp;
use niruaudio::engines::synth::params as sp;
use niruaudio::engines::synth::synth::Synth;
use niruaudio::plugin::{Note, NoteKind, Transport};
use tape::Tape;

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

impl Play {
    /// The Length macro as a factor on decay and release times (0.4x at
    /// 0, 1x at the default 50 %, 2.5x at 100 %).
    pub fn ring(&self) -> f32 {
        ((self.length.clamp(0.0, 1.0) - 0.5) * 2.64).exp2()
    }
}

/// Level trims (dB) per source and variant at the default macros, so all
/// sit within about 1.5 dB of each other (measured by
/// `tests::sources_are_level_matched`). Bowed Metal and Upright Bass are
/// level matched inside the modal engine; Tape Loop plays its audio as it
/// is (its other variants are trimmed to sit with Synced Loop).
pub const TRIM_DB: [[f32; 6]; 11] = [
    // Abyss
    [-11.2, -16.2, -12.8, -10.5, -9.9, -12.0],
    // Choir
    [2.2, -2.1, -2.4, -3.9, -1.9, -2.1],
    // Bowed Metal (modal)
    [-4.5, -7.8, -8.0, -5.1, -8.0, -5.8],
    // Felt Piano
    [-0.5, 0.6, -1.9, -0.7, -1.9, 0.9],
    // Vibraphone
    [-8.1, -6.6, -9.7, -10.0, -6.5, -10.1],
    // Strings
    [-6.9, -6.9, -6.7, -3.2, -4.5, -6.1],
    // Muted Brass
    [-3.1, -0.7, 2.1, -0.4, 2.1, -1.1],
    // Upright Bass (modal)
    [-8.9, -8.9, -7.4, -8.8, -8.3, -6.4],
    // Wavetable
    [-9.8, -10.1, -8.5, -13.0, -8.3, -9.6],
    // Tape Loop
    [0.0, -5.6, -2.0, -0.1, -4.1, -3.7],
    // Atmosphere
    [-9.9, -3.2, 1.2, 5.5, -1.1, 1.5],
];

/// Engine kinds.
pub(crate) const K_SYNTH: usize = 0;
pub(crate) const K_ENS: usize = 1;
pub(crate) const K_KEYS: usize = 2;
pub(crate) const K_MODAL: usize = 3;
pub(crate) const K_AMB: usize = 4;
pub(crate) const K_TAPE: usize = 5;
const KINDS: usize = 6;
const UNITS: usize = 2 * KINDS;
/// The longest engine value table (the synth's).
const VALS: usize = 160;
/// Notes queued for an engine between two renders.
const QUEUE: usize = 192;
/// A unit counts as silent after this long without sound (seconds).
const QUIET_S: f32 = 0.1;

pub(crate) fn kind_of(source: usize) -> usize {
    match source {
        SRC_ABYSS | SRC_WAVETABLE => K_SYNTH,
        SRC_CHOIR | SRC_STRINGS | SRC_BRASS => K_ENS,
        SRC_PIANO | SRC_VIBES => K_KEYS,
        SRC_METAL | SRC_BASS => K_MODAL,
        SRC_TAPE => K_TAPE,
        _ => K_AMB,
    }
}

enum Eng {
    Synth(Box<Synth>),
    Ens(Box<Ensemble>),
    Keys(Box<Keys>),
    Modal(Box<Modal>),
    Amb(Box<Ambience>),
    Tape(Box<Tape>),
}

/// The unit's own gain envelope: what its engine lacks of the ADSR.
#[derive(Clone, Copy)]
struct Gate {
    g: f32,
    /// 0 decay/sustain, 1 attack, 2 the dip before a swell.
    stage: u8,
}

struct Unit {
    kind: usize,
    eng: Eng,
    vals: [f32; VALS],
    /// The settings it plays with (frozen while it rings out).
    play: Play,
    ringing: bool,
    quiet: u32,
    notes: [Note; QUEUE],
    nn: usize,
    /// Per played key: the engine key sounding (with the octave), or -1.
    ekey: [i16; 128],
    /// Order of the keys sounding (for the voice limit).
    order: [u64; 128],
    /// Pianos: samples until a released key's damper falls (0: none).
    off_in: [u32; 128],
    nsound: usize,
    gate: Gate,
    /// The pitch offset last sent (semitones).
    sent_bend: f32,
    tone: [Svf; 2],
    tone_hz: f32,
    trim: f32,
}

const NOTE0: Note = Note {
    offset: 0,
    kind: NoteKind::AllOff { sound: false },
    channel: 0,
};

impl Unit {
    fn new(kind: usize, sr: f32, track: usize, play: Play) -> Box<Self> {
        let eng = match kind {
            K_SYNTH => Eng::Synth(Box::new(Synth::new(sr))),
            K_ENS => Eng::Ens(Box::new(Ensemble::new_dry(sr))),
            K_KEYS => Eng::Keys(Box::new(Keys::new(sr))),
            K_MODAL => Eng::Modal(Modal::new(sr)),
            K_AMB => {
                let mut a = Ambience::new(sr);
                a.reset(0x4d0 + track as u32 * 977);
                Eng::Amb(Box::new(a))
            }
            _ => Eng::Tape(Tape::new(sr, track)),
        };
        Box::new(Unit {
            kind,
            eng,
            vals: [0.0; VALS],
            play,
            ringing: false,
            quiet: 0,
            notes: [NOTE0; QUEUE],
            nn: 0,
            ekey: [-1; 128],
            order: [0; 128],
            off_in: [0; 128],
            nsound: 0,
            gate: Gate { g: 1.0, stage: 0 },
            sent_bend: f32::NAN,
            tone: [Svf::default(); 2],
            tone_hz: 20000.0,
            trim: 1.0,
        })
    }

    fn push(&mut self, kind: NoteKind) {
        if self.nn < QUEUE {
            self.notes[self.nn] = Note {
                offset: 0,
                kind,
                channel: 0,
            };
            self.nn += 1;
        }
    }

    fn reset(&mut self) {
        match &mut self.eng {
            Eng::Synth(e) => e.reset(),
            Eng::Ens(e) => e.reset(),
            Eng::Keys(e) => e.reset(),
            Eng::Modal(e) => e.reset(),
            Eng::Amb(e) => {
                e.all_off();
                e.reset(0x4d0);
            }
            Eng::Tape(e) => e.reset(),
        }
        self.ringing = false;
        self.quiet = 0;
        self.nn = 0;
        self.ekey = [-1; 128];
        self.off_in = [0; 128];
        self.nsound = 0;
        self.gate = Gate { g: 1.0, stage: 0 };
        self.sent_bend = f32::NAN;
        for s in self.tone.iter_mut() {
            s.reset();
        }
    }

    /// Start a played key (velocity already through the sensitivity).
    fn start(&mut self, p: &Play, key: u8, vel: f32, order: u64) {
        // The modal engine takes the played key and applies the octave,
        // tune and velocity sensitivity itself.
        let ek = if self.kind == K_MODAL {
            key
        } else {
            (key as i32 + 12 * p.octave).clamp(0, 127) as u8
        };
        if self.ekey[key as usize] >= 0 {
            self.stop_now(key);
        }
        // A phrase starts: the gate's attack (or the pianos' swell: a
        // short dip under what still rings, then the attack).
        if self.nsound == 0 {
            if self.kind == K_KEYS && p.attack > 0.03 {
                if self.gate.g > 0.01 {
                    self.gate.stage = 2;
                } else {
                    self.gate.g = 0.0;
                    self.gate.stage = 1;
                }
            } else {
                self.gate.stage = 1;
            }
        }
        self.ekey[key as usize] = ek as i16;
        self.order[key as usize] = order;
        self.nsound += 1;
        self.ringing = true;
        self.quiet = 0;
        match &mut self.eng {
            Eng::Modal(m) => m.note_on(
                &Play {
                    velocity: 1.0,
                    ..*p
                },
                ek,
                vel,
            ),
            Eng::Amb(a) => a.note_on(ek, vel),
            Eng::Tape(t) => t.note_on(p, ek, vel),
            _ => {
                // A key whose damper had not fallen yet ends first.
                if self.off_in[ek as usize] > 0 {
                    self.off_in[ek as usize] = 0;
                    self.push(NoteKind::Off {
                        key: ek,
                        velocity: 0.0,
                    });
                }
                self.push(NoteKind::On {
                    key: ek,
                    velocity: vel,
                });
            }
        }
    }

    /// Release a played key (with the pianos' long ring when wanted).
    fn stop(&mut self, p: &Play, key: u8, sr: f32) {
        let ek = self.ekey[key as usize];
        if ek < 0 {
            return;
        }
        self.ekey[key as usize] = -1;
        self.nsound = self.nsound.saturating_sub(1);
        let ek = ek as u8;
        match &mut self.eng {
            Eng::Modal(m) => m.note_off(p, ek),
            Eng::Amb(a) => a.note_off(ek),
            Eng::Tape(t) => t.note_off(ek),
            Eng::Keys(_) => {
                // The key rings on for the release, then the damper falls.
                let hold = (p.release * p.ring() - 0.3).max(0.0);
                if hold > 0.01 {
                    self.off_in[ek as usize] = (hold * sr).max(1.0) as u32;
                } else {
                    self.push(NoteKind::Off {
                        key: ek,
                        velocity: 0.0,
                    });
                }
            }
            _ => self.push(NoteKind::Off {
                key: ek,
                velocity: 0.0,
            }),
        }
    }

    /// Release a key at once (no long ring).
    fn stop_now(&mut self, key: u8) {
        let ek = self.ekey[key as usize];
        if ek < 0 {
            return;
        }
        self.ekey[key as usize] = -1;
        self.nsound = self.nsound.saturating_sub(1);
        let ek = ek as u8;
        let p = self.play;
        match &mut self.eng {
            Eng::Modal(m) => m.note_off(&p, ek),
            Eng::Amb(a) => a.note_off(ek),
            Eng::Tape(t) => t.note_off(ek),
            _ => {
                self.off_in[ek as usize] = 0;
                self.push(NoteKind::Off {
                    key: ek,
                    velocity: 0.0,
                })
            }
        }
    }

    /// Release everything sounding, dampers included.
    fn release_all(&mut self, p: &Play, sr: f32) {
        for k in 0..128u8 {
            if self.ekey[k as usize] >= 0 {
                self.stop(p, k, sr);
            }
        }
        self.flush_dampers();
    }

    fn flush_dampers(&mut self) {
        for k in 0..128u8 {
            if self.off_in[k as usize] > 0 {
                self.off_in[k as usize] = 0;
                self.push(NoteKind::Off {
                    key: k,
                    velocity: 0.0,
                });
            }
        }
    }

    fn engine_idle(&self) -> bool {
        match &self.eng {
            Eng::Synth(e) => e.voices.iter().all(|v| !v.active),
            Eng::Ens(e) => e.sounding() == 0,
            Eng::Keys(e) => !e.busy(),
            Eng::Modal(e) => e.idle(),
            Eng::Amb(e) => e.idle(),
            Eng::Tape(e) => e.idle(),
        }
    }

    /// Render into `l`/`r` (written). `cur`: the unit the keys play.
    fn render(&mut self, sr: f32, cur: bool, sample: &SampleRef, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let p = self.play;
        // Dampers that fall in this slice.
        for k in 0..128 {
            let o = self.off_in[k];
            if o > 0 {
                if o as usize <= n {
                    self.off_in[k] = 0;
                    self.push(NoteKind::Off {
                        key: k as u8,
                        velocity: 0.0,
                    });
                } else {
                    self.off_in[k] = o - n as u32;
                }
            }
        }
        // Pitch: fine tune and bend.
        let semis = p.bend + p.tune * 0.01;
        let range = match self.kind {
            K_SYNTH => 24.0,
            K_ENS => 2.0,
            K_KEYS => 12.0,
            _ => 0.0,
        };
        let moved = self.sent_bend.is_nan() || (semis - self.sent_bend).abs() > 1e-4;
        if range > 0.0 && moved {
            self.sent_bend = semis;
            // Keys tune by their A4; the bend carries only the bend.
            let b = if self.kind == K_KEYS { p.bend } else { semis };
            self.push(NoteKind::Bend((b / range).clamp(-1.0, 1.0)));
        }
        l.fill(0.0);
        r.fill(0.0);
        let notes = &self.notes[..self.nn];
        match &mut self.eng {
            Eng::Synth(e) => {
                let t = Transport {
                    playing: p.playing,
                    tempo: p.bpm,
                    beats: Some(p.beats),
                    ..Default::default()
                };
                e.process(&self.vals[..sp::COUNT], &t, 0, notes, l, r);
            }
            Eng::Ens(e) => e.process(&self.vals[..ep::COUNT], notes, l, r),
            Eng::Keys(e) => {
                let t = Transport {
                    playing: p.playing,
                    tempo: p.bpm,
                    beats: Some(p.beats),
                    ..Default::default()
                };
                e.process(&self.vals[..kp::COUNT], &t, notes, l, r);
            }
            Eng::Modal(e) => e.render(&p, l, r),
            Eng::Amb(e) => e.render(1.0, l, r),
            Eng::Tape(e) => {
                let held = self.nsound > 0;
                e.render(&p, sample.as_deref(), cur, held, l, r);
            }
        }
        self.nn = 0;
        // The tone filter (Atmosphere and Tape Loop take Darkness here).
        if self.tone_hz < 19000.0 {
            let c = svf_coefs(sr, self.tone_hz.min(0.45 * sr), 1.3);
            for i in 0..n {
                l[i] = self.tone[0].tick(l[i], &c).0;
                r[i] = self.tone[1].tick(r[i], &c).0;
            }
        }
        // The gate: decay to sustain while held, the pianos' swell.
        // (The synth and the modal engine have the whole ADSR.)
        let gp =
            !matches!(self.kind, K_MODAL | K_SYNTH) && !(self.kind == K_TAPE && p.variant == 0);
        if gp {
            let a_s = if self.kind == K_KEYS {
                p.attack.max(0.005)
            } else {
                0.005
            };
            let att = 1.0 / (a_s * sr);
            let dip = 1.0 / (0.006 * sr);
            let dk = (-6.9 / ((p.decay * p.ring()).max(0.01) * sr)).exp();
            let sus = p.sustain.clamp(0.0, 1.0);
            let held = self.nsound > 0;
            let g = &mut self.gate;
            for i in 0..n {
                match g.stage {
                    2 => {
                        g.g -= dip;
                        if g.g <= 0.0 {
                            g.g = 0.0;
                            g.stage = 1;
                        }
                    }
                    1 => {
                        g.g += att;
                        if g.g >= 1.0 {
                            g.g = 1.0;
                            g.stage = 0;
                        }
                    }
                    _ => {
                        if held {
                            g.g = sus + (g.g - sus) * dk;
                        }
                    }
                }
                let k = g.g * self.trim;
                l[i] *= k;
                r[i] *= k;
            }
        } else if self.trim != 1.0 {
            for i in 0..n {
                l[i] *= self.trim;
                r[i] *= self.trim;
            }
        }
        // Silent for a while with nothing held: the unit sleeps.
        let loud = l.iter().chain(r.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
        let busy = self.nsound > 0 || self.off_in.iter().any(|o| *o > 0);
        let tape_on = matches!(&self.eng, Eng::Tape(t) if t.busy());
        if loud < 1e-5 && !busy && !tape_on && self.engine_idle() {
            self.quiet += n as u32;
            if self.quiet as f32 > QUIET_S * sr {
                self.ringing = false;
            }
        } else {
            self.quiet = 0;
            self.ringing = true;
        }
        // Denormals and anything that went wrong never leave a source.
        for x in l.iter_mut().chain(r.iter_mut()) {
            if !x.is_finite() || x.abs() < 1e-20 {
                *x = 0.0;
            }
        }
    }
}

pub struct SourceBank {
    sr: f32,
    track: usize,
    units: [Box<Unit>; UNITS],
    /// The unit the keys play, and its (source, variant).
    cur: usize,
    id: Option<(usize, usize)>,
    sample: SampleRef,
    /// Keys down (played keys, as the track sends them) and their
    /// velocities (after the sensitivity).
    held: [bool; 128],
    vel: [f32; 128],
    order: u64,
    tl: [f32; 64],
    tr: [f32; 64],
}

impl SourceBank {
    pub fn new(sr: f32, track: usize) -> Box<Self> {
        let p = default_play();
        let units = std::array::from_fn(|i| Unit::new(i / 2, sr, track, p));
        let mut b = Box::new(SourceBank {
            sr,
            track,
            units,
            cur: 0,
            id: None,
            sample: None,
            held: [false; 128],
            vel: [0.0; 128],
            order: 0,
            tl: [0.0; 64],
            tr: [0.0; 64],
        });
        b.reset();
        b
    }

    pub fn reset(&mut self) {
        for u in self.units.iter_mut() {
            u.reset();
        }
        self.id = None;
        self.held = [false; 128];
        self.order = 0;
    }

    /// New Tape Loop audio (a file or a bounce); return the old one so
    /// it is freed off the audio thread.
    pub fn swap_sample(&mut self, s: SampleRef) -> SampleRef {
        for u in self.units.iter_mut() {
            if let Eng::Tape(t) = &mut u.eng {
                t.new_audio();
            }
        }
        std::mem::replace(&mut self.sample, s)
    }

    /// Make the unit for `p`'s source and variant current: a new one
    /// takes the held keys, the old one releases and rings out.
    fn follow(&mut self, p: &Play) {
        let want = (p.source.min(SOURCES.len() - 1), p.variant.min(5));
        if self.id == Some(want) {
            return;
        }
        let kind = kind_of(want.0);
        let first = self.id.is_none();
        let sr = self.sr;
        // The old unit releases what sounds.
        if !first {
            let old = self.cur;
            let op = self.units[old].play;
            self.units[old].release_all(&op, sr);
        }
        // The new one: the pair's unit not in use, else the quieter.
        let a = 2 * kind;
        let b = a + 1;
        let pick = if (!first && self.cur == a)
            || (self.cur != b && self.units[a].ringing && !self.units[b].ringing)
        {
            b
        } else {
            a
        };
        let u = &mut self.units[pick];
        if u.ringing {
            // Rang out two switches ago and still sounds: let it go.
            let up = u.play;
            u.release_all(&up, sr);
        }
        self.cur = pick;
        self.id = Some(want);
        let mut q = *p;
        q.source = want.0;
        q.variant = want.1;
        self.configure(pick, &q);
        for k in 0..128u8 {
            if self.held[k as usize] {
                let v = self.vel[k as usize];
                self.order += 1;
                let o = self.order;
                self.units[pick].start(&q, k, v, o);
            }
        }
    }

    fn configure(&mut self, u: usize, p: &Play) {
        let unit = &mut self.units[u];
        unit.play = *p;
        unit.trim = 10f32.powf(TRIM_DB[p.source.min(10)][p.variant.min(5)] / 20.0);
        unit.tone_hz = 20000.0;
        match &mut unit.eng {
            Eng::Synth(_) => voicing::synth(&mut unit.vals, p),
            Eng::Ens(_) => voicing::ensemble(&mut unit.vals, p),
            Eng::Keys(_) => voicing::keys(&mut unit.vals, p),
            Eng::Modal(_) => {}
            Eng::Amb(a) => {
                let (kind, chr, mot, att, rel) = voicing::ambience(p);
                a.set(kind, chr, mot, att, rel);
                unit.tone_hz = voicing::amb_tone(p);
            }
            Eng::Tape(_) => {
                unit.tone_hz = voicing::tape_tone(p);
            }
        }
    }

    pub fn note_on(&mut self, p: &Play, key: u8, vel: f32) {
        self.follow(p);
        let key = key.min(127);
        let s = p.velocity.clamp(0.0, 1.0);
        let vel = (1.0 - s * (1.0 - vel.clamp(0.0, 1.0))).clamp(0.02, 1.0);
        self.held[key as usize] = true;
        self.vel[key as usize] = vel;
        self.order += 1;
        let o = self.order;
        let cur = self.cur;
        let sr = self.sr;
        let u = &mut self.units[cur];
        // The voice limit: the oldest key releases (mono synth and
        // ensemble lines keep their own key stack for legato).
        // (The modal engine keeps its own voice limit.)
        let own_mono = u.kind == K_MODAL || (matches!(u.kind, K_SYNTH | K_ENS) && p.poly <= 1);
        let limit = p.poly.clamp(1, 16);
        if !own_mono && u.ekey[key as usize] < 0 {
            while u.nsound >= limit {
                let mut oldest = None;
                let mut best = u64::MAX;
                for k in 0..128 {
                    if u.ekey[k] >= 0 && u.order[k] < best {
                        best = u.order[k];
                        oldest = Some(k as u8);
                    }
                }
                match oldest {
                    Some(k) => {
                        let up = u.play;
                        u.stop(&up, k, sr);
                    }
                    None => break,
                }
            }
        }
        u.start(p, key, vel, o);
    }

    pub fn note_off(&mut self, p: &Play, key: u8) {
        let key = key.min(127);
        self.held[key as usize] = false;
        let sr = self.sr;
        // The key may sound in the unit it started in.
        for u in self.units.iter_mut() {
            if u.ekey[key as usize] >= 0 {
                let up = Play {
                    release: p.release,
                    length: p.length,
                    ..u.play
                };
                u.stop(&up, key, sr);
            }
        }
    }

    pub fn notes_off(&mut self) {
        self.held = [false; 128];
        let sr = self.sr;
        for u in self.units.iter_mut() {
            let up = u.play;
            u.release_all(&up, sr);
        }
    }

    pub fn kill(&mut self) {
        let id = self.id;
        let cur = self.cur;
        self.reset();
        // The track keeps its source: the next note plays where it was.
        if let Some(id) = id {
            self.id = Some(id);
            self.cur = cur;
        }
    }

    pub fn idle(&self) -> bool {
        self.units.iter().all(|u| !u.ringing)
            && !self
                .units
                .iter()
                .any(|u| matches!(&u.eng, Eng::Tape(t) if t.busy()))
    }

    pub fn tail_s(&self, p: &Play) -> f32 {
        let ring = p.ring();
        let rel = p.release * ring;
        let t = match kind_of(p.source) {
            K_SYNTH | K_ENS => rel * 1.3 + 0.5,
            K_KEYS => rel + 4.0 + 6.0 * p.length,
            K_MODAL => self.units[2 * K_MODAL].eng_tail(p),
            K_AMB => rel * 1.5 + 1.5,
            _ => rel * 1.6 + 0.3,
        };
        t.min(90.0)
    }

    pub fn render(&mut self, p: &Play, l: &mut [f32], r: &mut [f32]) {
        // The host's process sets this too; tests and the app's own
        // thread get it here (decaying partials never go denormal).
        let _guard = niruaudio::dsp::DenormalGuard::new();
        let n = l.len().min(r.len());
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        self.follow(p);
        // Live settings for the unit the keys play.
        let cur = self.cur;
        {
            let u = &mut self.units[cur];
            let mut q = *p;
            q.source = u.play.source;
            q.variant = u.play.variant;
            u.play = q;
            match &mut u.eng {
                Eng::Synth(_) => voicing::synth(&mut u.vals, &q),
                Eng::Ens(_) => voicing::ensemble(&mut u.vals, &q),
                Eng::Keys(_) => voicing::keys(&mut u.vals, &q),
                Eng::Amb(a) => {
                    let (kind, chr, mot, att, rel) = voicing::ambience(&q);
                    a.set(kind, chr, mot, att, rel);
                    u.tone_hz = voicing::amb_tone(&q);
                }
                Eng::Tape(t) => {
                    u.tone_hz = voicing::tape_tone(&q);
                    if q.variant == 0 && self.sample.is_some() && (q.playing || u.nsound > 0) {
                        u.ringing = true;
                        u.quiet = 0;
                    }
                    let _ = t;
                }
                Eng::Modal(_) => {}
            }
        }
        // Units ringing out keep their settings; only the song moves on.
        for (i, u) in self.units.iter_mut().enumerate() {
            if i != cur {
                u.play.bpm = p.bpm;
                u.play.beats = p.beats;
                u.play.playing = p.playing;
                u.play.bar_beats = p.bar_beats;
            }
        }
        let sr = self.sr;
        let mut pos = 0;
        while pos < n {
            let m = (n - pos).min(64);
            for i in 0..UNITS {
                let u = &mut self.units[i];
                if !u.ringing && i != cur {
                    continue;
                }
                if !u.ringing && u.nn == 0 && !matches!(&u.eng, Eng::Tape(_)) {
                    continue;
                }
                u.render(
                    sr,
                    i == cur,
                    &self.sample,
                    &mut self.tl[..m],
                    &mut self.tr[..m],
                );
                for k in 0..m {
                    l[pos + k] += self.tl[k];
                    r[pos + k] += self.tr[k];
                }
            }
            pos += m;
        }
        let _ = self.track;
    }
}

impl Unit {
    fn eng_tail(&self, p: &Play) -> f32 {
        match &self.eng {
            Eng::Modal(m) => m.tail_s(p),
            _ => p.release * p.ring() + 1.0,
        }
    }
}

/// The settings before the first slice.
pub(crate) fn default_play() -> Play {
    Play {
        source: 0,
        variant: 0,
        darkness: 0.4,
        motion: 0.3,
        length: 0.5,
        texture: 0.3,
        attack: 0.02,
        decay: 2.0,
        sustain: 1.0,
        release: 1.5,
        octave: 0,
        tune: 0.0,
        bend: 0.0,
        poly: 8,
        glide: 0.0,
        legato: false,
        velocity: 0.6,
        bpm: 120.0,
        beats: 0.0,
        playing: false,
        bar_beats: 4.0,
        seed: 0,
    }
}

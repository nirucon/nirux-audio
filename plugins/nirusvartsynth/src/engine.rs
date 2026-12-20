//! The instrument: two parts (VEIL, the bed, and WRAITH, the melody) on
//! the objects, the sympathetic strings between them, the PHANTOM sub,
//! the SHADOW field, the GHOST performer, the effects and the master. It
//! runs on a fixed control grid (every `CTRL` samples of the song since
//! the start), so the same notes give the same samples at any block size.
// Voices and parameters are walked by index.
#![allow(clippy::needless_range_loop)]
use crate::dsp::{db, unit, Hp2, Lp1, Svf};
use crate::fx::{Bbd, Crumble, Drive, Duck, Rot, Space};
use crate::ghost::{Ghost, GhostNote};
use crate::objects::morph;
use crate::params::*;
use crate::shadow::Shadow;
use crate::voice::{PartSet, Voice, CTRL};
use niruaudio::music::Scale;
use niruaudio::plugin::{Note, NoteKind, Transport};

pub const NV: usize = 6;
pub const NW: usize = 4;
pub const NG: usize = 3;
pub const NS: usize = 2;

/// Pending parameter changes the engine made itself (pads, OMEN).
pub const SETS: usize = 32;

/// The octave choices in semitones.
const OCT_ST: [f32; 4] = [-24.0, -12.0, 0.0, 12.0];

/// Smoothed values (control rate).
#[derive(Clone, Copy, Debug, Default)]
struct Smooth {
    vd: f32,
    sh: f32,
    rot: f32,
    sp: f32,
    wb: f32,
    gh: f32,
    drv: f32,
    dark: f32,
    vmorph: f32,
    phantom: f32,
    sym: f32,
    vsend_s: f32,
    vsend_d: f32,
    wsend_s: f32,
    wsend_d: f32,
    duck: f32,
    tone: f32,
    carve: f32,
    motion: f32,
    tune: f32,
    size: f32,
    damp: f32,
    bbd_fb: f32,
    bbd_mix: f32,
    drag: f32,
    crum_fb: f32,
    crum_mix: f32,
    width: f32,
    out: f32,
    sink: f32,
    bbd_t: f32,
    crum_t: f32,
}

pub struct Engine {
    sr: f32,
    pub veil: [Voice; NV],
    pub wraith: [Voice; NW],
    pub ghosts: [Voice; NG],
    pub sym: [Voice; NS],
    pub vps: PartSet,
    pub wps: PartSet,
    gps: PartSet,
    sps: PartSet,
    pub shadow: Shadow,
    pub ghost: Ghost,
    drive_v: Drive,
    drive_w: Drive,
    rot: Rot,
    bbd: Bbd,
    crumble: Crumble,
    pub space: Space,
    duck: Duck,
    hp: [[Hp2; 2]; 2],
    tone: [Lp1; 2],
    sm: Smooth,
    first: bool,
    /// Song samples since the start.
    pub now: u64,
    pub vals: [f32; COUNT],
    ov: [Option<(f32, f32)>; COUNT],
    pub sets: [(usize, f32); SETS],
    pub nsets: usize,
    // Routing.
    veil_down: [bool; 128],
    wraith_down: [bool; 128],
    mono_stack: [u8; 16],
    mono_n: usize,
    chord: [u8; 6],
    chord_n: usize,
    pedal: bool,
    hold_was: bool,
    pub wheel: f32,
    aftertouch: f32,
    bend: f32,
    age: u64,
    last_wraith: f32,
    pub root_pc: u8,
    pub scale_ix: usize,
    seed: u32,
    rnd: u64,
    /// The app's PLAY holds the bed on the root.
    bed: bool,
    // The screen.
    pub last_pad: i32,
    pub pad_age: f32,
    pub omens: u32,
    pub tail_s: f32,
    // Scratch (one segment).
    vl: [f32; CTRL],
    vr: [f32; CTRL],
    vm: [f32; CTRL],
    wl: [f32; CTRL],
    wr: [f32; CTRL],
    wm: [f32; CTRL],
    gl: [f32; CTRL],
    gr: [f32; CTRL],
    gm: [f32; CTRL],
    ph: [f32; CTRL],
    shl: [f32; CTRL],
    shr: [f32; CTRL],
    bbd_wow: f32,
    /// How much the melody is sounding (smoothed), and the bed's filter
    /// that makes room for it (it closes toward the melody's lowest note
    /// by the Duck amount).
    pub room: f32,
    bed_lp: [Svf; 4],
    sh_lp: [Svf; 4],
    /// Levels for the screen.
    pub meter: [f32; 4],
    /// Which parts reach the output (measuring): 1 the bed (with the
    /// sympathetic strings and the phantom), 2 the melody, 4 the ghost,
    /// 8 the shadow, 16 the effects' returns. Everything else runs as
    /// always, so a stem is exactly its share of the mix.
    pub stems: u8,
}

fn want_on(v: f32) -> bool {
    v >= 0.5
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        let mk = |base: u32| -> Voice { Voice::new(base) };
        let mut sym: [Voice; NS] = std::array::from_fn(|k| mk(900 + k as u32));
        for s in sym.iter_mut() {
            s.sym = true;
        }
        let mut hp = [[Hp2::default(); 2]; 2];
        for h in hp.iter_mut().flatten() {
            h.set(sr, 23.0);
        }
        Engine {
            sr,
            veil: std::array::from_fn(|k| mk(100 + k as u32)),
            wraith: std::array::from_fn(|k| mk(200 + k as u32)),
            ghosts: std::array::from_fn(|k| mk(300 + k as u32)),
            sym,
            vps: PartSet::default(),
            wps: PartSet::default(),
            gps: PartSet::default(),
            sps: PartSet::default(),
            shadow: Shadow::new(sr, 0x5ad0),
            ghost: Ghost::new(),
            drive_v: Drive::default(),
            drive_w: Drive::default(),
            rot: Rot::new(sr, 0x707),
            bbd: Bbd::new(sr),
            crumble: Crumble::new(sr, 0xc4b),
            space: Space::new(sr),
            duck: Duck::new(),
            hp,
            tone: [Lp1::default(); 2],
            sm: Smooth::default(),
            first: true,
            now: 0,
            vals: std::array::from_fn(|i| PARAMS[i].default),
            ov: [None; COUNT],
            sets: [(0, 0.0); SETS],
            nsets: 0,
            veil_down: [false; 128],
            wraith_down: [false; 128],
            mono_stack: [0; 16],
            mono_n: 0,
            chord: [0; 6],
            chord_n: 0,
            pedal: false,
            hold_was: false,
            wheel: 0.0,
            aftertouch: 0.0,
            bend: 0.0,
            age: 0,
            last_wraith: 60.0,
            root_pc: 2,
            scale_ix: 1,
            seed: 1,
            rnd: 0,
            bed: false,
            last_pad: -1,
            pad_age: 99.0,
            omens: 0,
            tail_s: 10.0,
            vl: [0.0; CTRL],
            vr: [0.0; CTRL],
            vm: [0.0; CTRL],
            wl: [0.0; CTRL],
            wr: [0.0; CTRL],
            wm: [0.0; CTRL],
            gl: [0.0; CTRL],
            gr: [0.0; CTRL],
            gm: [0.0; CTRL],
            ph: [0.0; CTRL],
            shl: [0.0; CTRL],
            shr: [0.0; CTRL],
            bbd_wow: 0.0,
            room: 0.0,
            bed_lp: [Svf::default(); 4],
            sh_lp: [Svf::default(); 4],
            meter: [0.0; 4],
            stems: 31,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    pub fn reset(&mut self) {
        for v in self
            .veil
            .iter_mut()
            .chain(self.wraith.iter_mut())
            .chain(self.ghosts.iter_mut())
            .chain(self.sym.iter_mut())
        {
            v.reset();
        }
        self.shadow.reset();
        self.ghost.reset();
        self.rot.reset();
        self.bbd.reset();
        self.crumble.reset();
        self.space.reset();
        self.duck = Duck::new();
        self.room = 0.0;
        for f in self.bed_lp.iter_mut().chain(self.sh_lp.iter_mut()) {
            f.reset();
        }
        self.now = 0;
        self.first = true;
        self.veil_down = [false; 128];
        self.wraith_down = [false; 128];
        self.mono_n = 0;
        self.chord_n = 0;
        self.pedal = false;
        self.hold_was = false;
        self.wheel = 0.0;
        self.aftertouch = 0.0;
        self.bend = 0.0;
        self.rnd = 0;
        self.bed = false;
    }

    fn rand(&mut self) -> f32 {
        self.rnd += 1;
        unit(self.seed ^ 0x51ab, self.rnd)
    }

    /// The engine changes a parameter itself: at once here, and reported
    /// to the host (`sets`).
    pub fn set(&mut self, i: usize, v: f32, incoming: f32) {
        let v = PARAMS[i].sanitize(v);
        self.vals[i] = v;
        self.ov[i] = Some((v, incoming));
        if self.nsets < SETS {
            self.sets[self.nsets] = (i, v);
            self.nsets += 1;
        }
    }

    fn set_own(&mut self, i: usize, v: f32) {
        let incoming = self.ov[i].map_or(self.vals[i], |o| o.1);
        self.set(i, v, incoming);
    }

    /// The bed is latched (Hold, the pedal or the app's PLAY).
    pub fn hold_shown(&self) -> bool {
        self.hold_active()
    }

    fn hold_active(&self) -> bool {
        want_on(self.vals[HOLD]) || self.pedal || self.bed
    }

    fn scale(&self) -> Scale {
        Scale::new(
            self.root_pc as usize,
            SCALE_MUSIC[(self.vals[SCALE] as usize).min(7)],
        )
    }

    /// The root in Hz in the octave 55..110 Hz.
    pub fn root_hz(&self) -> f32 {
        let f = 440.0 * ((self.root_pc as f32 + 36.0 - 69.0) / 12.0).exp2();
        if f < 55.0 {
            f * 2.0
        } else {
            f
        }
    }

    // ------------------------------------------------------------ notes

    fn veil_note(&self, key: u8) -> f32 {
        key as f32 + OCT_ST[(self.vals[VEIL_OCTAVE] as usize).min(3)]
    }

    fn wraith_note(&self, key: u8) -> f32 {
        key as f32 + OCT_ST[(self.vals[WRAITH_OCTAVE] as usize).min(3)]
    }

    fn start_veil(&mut self, key: u8, vel: f32) {
        self.age += 1;
        let note = self.veil_note(key);
        let i = pick(&self.veil, key);
        let age = self.age;
        let sr = self.sr;
        let v = &mut self.veil[i];
        v.start(key, note, vel, None, age);
        if !v.deferred() {
            v.strike_for(sr, &self.vps);
        }
        if self.vals[ROOT] < 0.5 {
            // Follow: the lowest bed note sets the root.
            let low = (0..128)
                .find(|&k| self.veil_down[k])
                .unwrap_or(key as usize);
            self.root_pc = ((low as u8).min(key)) % 12;
        }
    }

    fn release_veil(&mut self, key: u8) {
        for v in self.veil.iter_mut() {
            if v.active && v.gate && v.key == key {
                v.release();
            }
        }
    }

    fn release_unheld_veil(&mut self) {
        for v in self.veil.iter_mut() {
            if v.active && v.gate && !self.veil_down[v.key as usize] {
                v.release();
            }
        }
    }

    fn start_wraith(&mut self, key: u8, vel: f32) {
        self.age += 1;
        let note = self.wraith_note(key);
        let mono = want_on(self.vals[WRAITH_MONO]);
        let glide = self.vals[WRAITH_GLIDE] > 0.5;
        let from = if glide { Some(self.last_wraith) } else { None };
        let sr = self.sr;
        if mono {
            let v = &mut self.wraith[0];
            if v.active && v.gate {
                v.glide_to(key, note, vel);
            } else {
                v.start(key, note, vel, from, self.age);
                v.strike_for(sr, &self.wps);
            }
        } else {
            let i = pick(&self.wraith, key);
            let age = self.age;
            let v = &mut self.wraith[i];
            v.start(key, note, vel, from, age);
            if !v.deferred() {
                v.strike_for(sr, &self.wps);
            }
        }
        self.last_wraith = note;
        // Sympathy: the bed's object answers where the pitches relate.
        let sym = self.sm.sym;
        if sym > 0.001 {
            let f = crate::dsp::midi_hz(note);
            for v in self.veil.iter_mut().chain(self.sym.iter_mut()) {
                if v.active || v.sym {
                    let rel = relation(f, v.f0);
                    if rel > 0.0 {
                        v.touch(sym * vel * rel * 0.5);
                    }
                }
            }
        }
    }

    fn release_wraith(&mut self, key: u8) {
        let mono = want_on(self.vals[WRAITH_MONO]);
        if mono {
            // Back to the last key still held.
            if self.mono_n > 0 {
                let k = self.mono_stack[self.mono_n - 1];
                let note = self.wraith_note(k);
                let v = &mut self.wraith[0];
                if v.key == key {
                    v.glide_to(k, note, v.vel);
                }
                return;
            }
        }
        for v in self.wraith.iter_mut() {
            if v.active && v.gate && v.key == key {
                v.release();
            }
        }
    }

    fn ghost_note(&mut self, g: GhostNote) {
        let pitch = g.pitch + OCT_ST[(self.vals[WRAITH_OCTAVE] as usize).min(3)];
        if g.vel > 0.0 {
            self.age += 1;
            let i = pick(&self.ghosts, g.key);
            let age = self.age;
            let sr = self.sr;
            let v = &mut self.ghosts[i];
            v.start(g.key, pitch, g.vel, None, age);
            if !v.deferred() {
                v.strike_for(sr, &self.gps);
            }
        } else {
            for v in self.ghosts.iter_mut() {
                if v.active && v.gate && v.key == g.key {
                    v.release();
                }
            }
        }
    }

    /// A pad (bank A actions 36 to 43, bank B objects 44 to 51).
    pub fn pad(&mut self, key: u8, vel: f32) {
        self.last_pad = key as i32;
        self.pad_age = 0.0;
        match key {
            36 => {
                let v = if want_on(self.vals[HOLD]) { 0.0 } else { 1.0 };
                self.set_own(HOLD, v);
            }
            37 => {
                let sr = self.sr;
                let mut any = false;
                for v in self.veil.iter_mut() {
                    if v.active && v.gate {
                        v.strike(sr, 0.6 * vel, 0.4 + 0.6 * vel);
                        any = true;
                    }
                }
                if !any {
                    for v in self.sym.iter_mut() {
                        v.touch(vel * 0.8);
                    }
                }
            }
            38 => {
                let v = if want_on(self.vals[FREEZE]) { 0.0 } else { 1.0 };
                self.set_own(FREEZE, v);
            }
            39 => {
                self.ghost.summon(self.now, (0.3 * self.sr) as u64);
            }
            40 => self.omen(),
            41 => {
                let v = (self.vals[VEIL_OBJECT] as usize + 1) % 8;
                self.set_own(VEIL_OBJECT, v as f32);
            }
            42 => {
                let v = if want_on(self.vals[SINK]) { 0.0 } else { 1.0 };
                self.set_own(SINK, v);
            }
            43 => self.hush(false),
            44..=51 => self.set_own(VEIL_OBJECT, (key - 44) as f32),
            _ => {}
        }
    }

    /// Let everything go: notes, the latch, the ghost's queue.
    pub fn hush(&mut self, hard: bool) {
        self.veil_down = [false; 128];
        self.wraith_down = [false; 128];
        self.mono_n = 0;
        for v in self
            .veil
            .iter_mut()
            .chain(self.wraith.iter_mut())
            .chain(self.ghosts.iter_mut())
        {
            if hard {
                v.kill();
            } else {
                v.release();
            }
        }
        if want_on(self.vals[HOLD]) {
            self.set_own(HOLD, 0.0);
        }
        self.ghost.hush();
        if hard {
            self.bbd.reset();
            self.crumble.reset();
            self.space.reset();
            for v in self.sym.iter_mut() {
                v.kill();
                v.active = true;
            }
        }
    }

    /// OMEN: a new sound within dark limits, from the seed and a counter.
    pub fn omen(&mut self) {
        self.omens += 1;
        let r = |e: &mut Engine| e.rand();
        let pick8 = |e: &mut Engine| (e.rand() * 8.0).min(7.0).floor();
        let vo = pick8(self);
        let mut vt = pick8(self);
        if vt == vo {
            vt = (vo + 3.0) % 8.0;
        }
        let wo = pick8(self);
        let vex = [1.0, 2.0, 3.0, 1.0, 3.0][(r(self) * 5.0).min(4.0) as usize];
        let wex = [0.0, 0.0, 1.0, 3.0, 0.0][(r(self) * 5.0).min(4.0) as usize];
        let sets: [(usize, f32); 17] = [
            (VEIL_OBJECT, vo),
            (VEIL_MORPH_TO, vt),
            (VEIL_MORPH, 70.0 * r(self)),
            (VEIL_EXCITE, vex),
            (VEIL_PRESSURE, 30.0 + 50.0 * r(self)),
            (VEIL_DECAY, 6000.0 + 24000.0 * r(self)),
            (WRAITH_OBJECT, wo),
            (WRAITH_EXCITE, wex),
            (SHADOW_TONE, 150.0 * 10f32.powf(r(self))),
            (SHADOW_CARVE, 50.0 + 45.0 * r(self)),
            (PHANTOM, 20.0 + 50.0 * r(self)),
            (SYMPATHY, 20.0 + 50.0 * r(self)),
            (DARKER, 45.0 + 45.0 * r(self)),
            (SPACE_SIZE, 40.0 + 60.0 * r(self)),
            (SPACE_DECAY, 5000.0 + 35000.0 * r(self)),
            (BBD_DRAG, 70.0 * r(self)),
            (SCALE, (r(self) * 8.0).min(7.0).floor()),
        ];
        for (i, v) in sets {
            self.set_own(i, v);
        }
    }

    /// The app's PLAY: the bed holds the root's chord (root, fifth,
    /// octave) without MIDI; STOP lets it go.
    pub fn play_bed(&mut self, on: bool) {
        if on == self.bed {
            return;
        }
        self.bed = on;
        let root = 36 + self.root_pc;
        let keys = [root, root + 7, root + 12];
        if on {
            for k in keys {
                self.start_veil(k, 0.7);
            }
        } else {
            for k in keys {
                if !self.veil_down[k as usize] {
                    self.release_veil(k);
                }
            }
        }
    }

    /// One event, at `self.now` (the loop splits the block at each one).
    fn note(&mut self, n: &Note) {
        let pad_ch = self.vals[PAD_CH] as u8;
        match n.kind {
            NoteKind::On { key, velocity } => {
                if pad_ch > 0 && n.channel + 1 == pad_ch && (36..=51).contains(&key) {
                    self.pad(key, velocity);
                    return;
                }
                let source = self.vals[VEIL_SOURCE] as usize;
                let to_veil = match source {
                    SRC_ZONE => key < SPLIT_LO + self.vals[SPLIT] as u8,
                    SRC_CHANNEL => n.channel == self.vals[VEIL_CHANNEL] as u8,
                    _ => false,
                };
                if to_veil {
                    if self.hold_active() && !self.veil_down.iter().any(|d| *d) {
                        // A new chord replaces the latched one.
                        for v in self.veil.iter_mut() {
                            if v.active && v.gate {
                                v.release();
                            }
                        }
                    }
                    self.veil_down[key as usize] = true;
                    self.start_veil(key, velocity);
                } else {
                    if !self.wraith_down.iter().any(|d| *d) {
                        self.chord_n = 0;
                    }
                    if self.chord_n < self.chord.len() {
                        self.chord[self.chord_n] = key;
                        self.chord_n += 1;
                    }
                    self.wraith_down[key as usize] = true;
                    if self.mono_n < 16 {
                        self.mono_stack[self.mono_n] = key;
                        self.mono_n += 1;
                    }
                    self.ghost.record(self.now, key, velocity);
                    self.start_wraith(key, velocity);
                }
            }
            NoteKind::Off { key, .. } => {
                if pad_ch > 0 && n.channel + 1 == pad_ch && (36..=51).contains(&key) {
                    return;
                }
                let k = key as usize;
                if self.veil_down[k] {
                    self.veil_down[k] = false;
                    if !self.hold_active() {
                        self.release_veil(key);
                    }
                } else if self.wraith_down[k] {
                    self.wraith_down[k] = false;
                    if let Some(p) = self.mono_stack[..self.mono_n]
                        .iter()
                        .position(|x| *x == key)
                    {
                        for j in p..self.mono_n - 1 {
                            self.mono_stack[j] = self.mono_stack[j + 1];
                        }
                        self.mono_n -= 1;
                    }
                    self.ghost.record(self.now, key, 0.0);
                    self.release_wraith(key);
                } else {
                    // A note that changed part while held (a moved split).
                    self.release_veil(key);
                    self.release_wraith(key);
                }
            }
            NoteKind::Choke { key } => {
                for v in self.veil.iter_mut().chain(self.wraith.iter_mut()) {
                    if v.active && v.key == key {
                        v.kill();
                    }
                }
            }
            NoteKind::Bend(b) => self.bend = b,
            NoteKind::Cc(1, v) => self.wheel = v,
            NoteKind::Cc(64, v) => self.pedal = v >= 0.5,
            NoteKind::Pressure(v) => self.aftertouch = v,
            NoteKind::AllOff { sound } => self.hush(sound),
            _ => {}
        }
    }

    // ------------------------------------------------------------ control

    fn control(&mut self) {
        let sr = self.sr;
        let dt = CTRL as f32 / sr;
        let v = self.vals;
        // Smoothing (the first step jumps).
        let a = if self.first {
            1.0
        } else {
            (dt / 0.04).min(1.0)
        };
        self.first = false;
        let sm = &mut self.sm;
        let go = |x: &mut f32, t: f32| *x += (t - *x) * a;
        go(&mut sm.vd, v[VEIL_DEPTH] * 0.01);
        go(&mut sm.sh, v[SHADOW] * 0.01);
        go(&mut sm.rot, v[ROT] * 0.01);
        go(&mut sm.sp, v[SPACE] * 0.01);
        go(&mut sm.wb, v[WRAITH_BODY] * 0.01);
        go(&mut sm.gh, v[GHOST] * 0.01);
        go(&mut sm.drv, v[DRIVE] * 0.01);
        go(&mut sm.dark, v[DARKER] * 0.01);
        go(&mut sm.vmorph, v[VEIL_MORPH] * 0.01);
        go(&mut sm.phantom, v[PHANTOM] * 0.01);
        go(&mut sm.sym, v[SYMPATHY] * 0.01);
        go(&mut sm.vsend_s, v[VEIL_SPACE] * 0.01);
        go(&mut sm.vsend_d, v[VEIL_DELAY] * 0.01);
        go(&mut sm.wsend_s, v[WRAITH_SPACE] * 0.01);
        go(&mut sm.wsend_d, v[WRAITH_DELAY] * 0.01);
        go(&mut sm.duck, v[DUCK] * 0.01);
        go(&mut sm.tone, v[SHADOW_TONE].ln());
        go(&mut sm.carve, v[SHADOW_CARVE] * 0.01);
        go(&mut sm.motion, v[SHADOW_MOTION] * 0.01);
        go(&mut sm.tune, v[TUNING] * 0.01);
        go(&mut sm.size, v[SPACE_SIZE] * 0.01);
        go(&mut sm.damp, v[SPACE_DAMP] * 0.01);
        go(&mut sm.bbd_fb, v[BBD_FEEDBACK] * 0.01);
        go(&mut sm.bbd_mix, v[BBD_MIX] * 0.01);
        go(&mut sm.drag, v[BBD_DRAG] * 0.01);
        go(&mut sm.crum_fb, v[CRUMBLE_FEEDBACK] * 0.01);
        go(&mut sm.crum_mix, v[CRUMBLE_MIX] * 0.01);
        go(&mut sm.width, v[WIDTH] * 0.01);
        go(&mut sm.out, db(v[OUTPUT]));
        go(&mut sm.sink, if want_on(v[SINK]) { 1.0 } else { 0.0 });
        go(&mut sm.bbd_t, v[BBD_TIME] * 0.001 * sr);
        go(&mut sm.crum_t, v[CRUMBLE_TIME] * 0.001 * sr);
        let sm = self.sm;
        self.seed = v[SEED] as u32 + 1;
        if v[ROOT] >= 0.5 {
            self.root_pc = (v[ROOT] as u8 - 1).min(11);
        }
        self.scale_ix = (v[SCALE] as usize).min(7);
        // The latch.
        let hold = self.hold_active();
        if hold != self.hold_was {
            if hold && v[VEIL_SOURCE] as usize == SRC_LATCH {
                // Latch: the melody's last chord becomes the bed.
                let held: [u8; 6] = self.chord;
                for &k in held.iter().take(self.chord_n) {
                    self.start_veil(k, 0.7);
                }
            }
            if !hold {
                self.release_unheld_veil();
            }
            self.hold_was = hold;
        }
        // The parts.
        let d = sm.dark;
        let tilt_extra = 1.0 * d - 0.2;
        let bright = (1.15 - 0.85 * d).max(0.1);
        let press = |e: usize, p: f32, wheel: f32, at: f32| -> f32 {
            let extra = wheel * 0.8 + at * 0.6;
            if e == EX_STRIKE {
                extra
            } else {
                p + extra
            }
        };
        let vex = (v[VEIL_EXCITE] as usize).min(3);
        let wex = (v[WRAITH_EXCITE] as usize).min(3);
        let vo = morph(
            v[VEIL_OBJECT] as usize,
            v[VEIL_MORPH_TO] as usize,
            sm.vmorph,
        );
        let evolve = v[VEIL_EVOLVE] * 0.01;
        self.vps = PartSet {
            obj: vo,
            decay_s: v[VEIL_DECAY] * 0.001 * (0.5 + sm.vd),
            tilt_extra,
            bright,
            excite: vex,
            pressure: press(vex, v[VEIL_PRESSURE] * 0.01, self.wheel, self.aftertouch),
            attack_s: v[VEIL_ATTACK] * 0.001,
            release_s: v[VEIL_RELEASE] * 0.001,
            evolve,
            modes: (10.0 + 6.0 * sm.vd).round() as usize,
            width: 1.0,
            phantom: sm.phantom * (0.5 + 0.5 * sm.vd) * (1.0 + 0.5 * d),
            phantom_depth: (v[PHANTOM_DEPTH] as usize).min(1),
            glide_s: 0.25,
        };
        let wo = morph(v[WRAITH_OBJECT] as usize, v[WRAITH_OBJECT] as usize, 0.0);
        self.wps = PartSet {
            obj: wo,
            decay_s: v[WRAITH_DECAY] * 0.001 * (0.4 + 1.2 * sm.wb),
            tilt_extra: tilt_extra * 0.7,
            bright: (bright * (0.7 + 0.5 * sm.wb)).min(1.2),
            excite: wex,
            pressure: press(wex, v[WRAITH_PRESSURE] * 0.01, self.wheel, self.aftertouch),
            attack_s: v[WRAITH_ATTACK] * 0.001,
            release_s: v[WRAITH_RELEASE] * 0.001,
            evolve: 0.0,
            modes: (8.0 + 8.0 * sm.wb).round() as usize,
            width: 0.8,
            phantom: 0.0,
            phantom_depth: 0,
            glide_s: v[WRAITH_GLIDE] * 0.001,
        };
        self.gps = PartSet {
            decay_s: self.wps.decay_s * 1.3,
            tilt_extra: tilt_extra + 0.35,
            bright: bright * 0.6,
            glide_s: 0.08,
            ..self.wps
        };
        self.sps = PartSet {
            obj: vo,
            decay_s: (v[VEIL_DECAY] * 0.001).min(6.0),
            tilt_extra,
            bright,
            excite: EX_STRIKE,
            pressure: 0.0,
            attack_s: 0.01,
            release_s: 3.0,
            evolve: 0.0,
            modes: 12,
            width: 1.0,
            phantom: 0.0,
            phantom_depth: 0,
            glide_s: 1.0,
        };
        // Pitch bend: the melody only.
        let bst = BEND_ST[(v[BEND_RANGE] as usize).min(5)] * self.bend;
        for w in self.wraith.iter_mut() {
            w.bend += (bst - w.bend) * (dt / 0.015).min(1.0);
        }
        // The sympathetic strings sit on the root and its fifth.
        let root_note = 36.0 + self.root_pc as f32;
        let sc = self.scale();
        let fifth = (sc.snap(self.root_pc as i32 + 7) - self.root_pc as i32) as f32;
        self.sym[0].target = root_note;
        self.sym[1].target = root_note + fifth;
        for s in self.sym.iter_mut() {
            s.active = true;
            s.key = s.target as u8;
        }
        // Continuous sympathy: held melody notes keep the bed's object
        // singing where they relate.
        if sm.sym > 0.001 {
            for wi in 0..NW {
                let w = &self.wraith[wi];
                if !(w.active && w.gate) {
                    continue;
                }
                let (fw, lw) = (w.f0, w.level);
                for vv in self.veil.iter_mut().chain(self.sym.iter_mut()) {
                    if vv.active || vv.sym {
                        let rel = relation(fw, vv.f0);
                        if rel > 0.0 {
                            vv.sym_cont = vv
                                .sym_cont
                                .max(sm.sym * rel * (0.2 + 4.0 * lw).min(1.0) * 0.5);
                        }
                    }
                }
            }
        }
        // Voices' control steps.
        for x in self.veil.iter_mut() {
            if x.active {
                x.control(sr, &self.vps, 0.0);
            }
        }
        for x in self.wraith.iter_mut() {
            if x.active {
                x.control(sr, &self.wps, 0.0);
            }
        }
        let drift = v[GHOST_DRIFT] * 0.01;
        for (k, x) in self.ghosts.iter_mut().enumerate() {
            if x.active {
                let c = drift
                    * 18.0
                    * crate::dsp::sin_turns(self.now as f32 / sr * 0.07 + k as f32 * 0.31);
                x.control(sr, &self.gps, c);
            }
        }
        for x in self.sym.iter_mut() {
            x.control(sr, &self.sps, 0.0);
        }
        // The ghost.
        let wait = v[GHOST_WAIT] * 0.001 * sr;
        self.ghost.control(self.now, sr, self.seed, sm.gh, wait);
        let mut gq: [Option<GhostNote>; 16] = [None; 16];
        let mut gn = 0;
        let forget = v[GHOST_FORGET] * 0.01;
        self.ghost.events(
            self.now,
            CTRL,
            sr,
            self.seed,
            forget,
            drift,
            sm.gh,
            wait,
            &sc,
            &mut |g| {
                if gn < 16 {
                    gq[gn] = Some(g);
                    gn += 1;
                }
            },
        );
        for g in gq.iter().take(gn).flatten() {
            self.ghost_note(*g);
        }
        // The shadow's holes: melody first, then the bed, then ghosts and
        // overtones.
        let mut want = [(0u32, 0.0f32, 0.0f32); 24];
        let mut nw = 0;
        let carve = 0.55 + 0.45 * sm.carve;
        let mut push = |id: u32, hz: f32, dep: f32| {
            if nw < want.len() && hz > 30.0 && hz < sr * 0.4 && dep > 0.01 {
                want[nw] = (id, hz, dep);
                nw += 1;
            }
        };
        let presence = |x: &Voice| -> f32 {
            if !x.active {
                0.0
            } else if x.gate {
                1.0
            } else {
                (x.level * 40.0).min(1.0)
            }
        };
        for h in 1..=3u32 {
            for (i, x) in self.wraith.iter().enumerate() {
                let p = presence(x);
                if p > 0.0 {
                    push(
                        1000 + i as u32 * 8 + h,
                        x.f0 * h as f32,
                        carve * p / h as f32,
                    );
                }
            }
            if h <= 2 {
                for (i, x) in self.veil.iter().enumerate() {
                    let p = presence(x);
                    if p > 0.0 {
                        push(
                            2000 + i as u32 * 8 + h,
                            x.f0 * h as f32,
                            carve * p / h as f32,
                        );
                    }
                }
            }
            if h == 1 {
                for (i, x) in self.ghosts.iter().enumerate() {
                    let p = presence(x);
                    if p > 0.0 {
                        push(3000 + i as u32 * 8 + h, x.f0, carve * p * 0.8);
                    }
                }
            }
        }
        let root_hz = self.root_hz();
        let third = (sc.snap(self.root_pc as i32 + 3) - self.root_pc as i32) as f32;
        self.shadow.control(
            dt,
            &want[..nw],
            sm.tone.exp() * (1.0 - 0.6 * d),
            sm.carve,
            sm.motion,
            root_hz,
            (third / 12.0).exp2(),
            (fifth / 12.0).exp2() * 2.0,
        );
        // The effects.
        self.drive_v.set(sr, d);
        self.drive_w.set(sr, d);
        self.bbd.set(d);
        self.bbd_wow = self.bbd.control(dt);
        let space_amt = sm.sp;
        self.space.control(
            dt,
            sm.size,
            v[SPACE_DECAY] * 0.001 * (0.6 + 0.8 * space_amt),
            (sm.damp + 0.4 * d).min(1.0),
            sm.tune,
            sr / root_hz,
            want_on(v[FREEZE]),
            sm.sink,
        );
        let tone_hz = 16000.0 * (1.0 - d) * (1.0 - d) + 900.0;
        for t in self.tone.iter_mut() {
            t.set(sr, tone_hz);
        }
        // Room for the melody: the bed darkens under it, the shadow and
        // the returns step back.
        let mut mel = 0.0f32;
        let mut low = f32::MAX;
        for x in self.wraith.iter().chain(self.ghosts.iter()) {
            if x.active {
                let p = if x.gate {
                    1.0
                } else {
                    (x.level * 30.0).min(1.0)
                };
                if p > 0.05 {
                    mel = mel.max(p);
                    low = low.min(x.f0);
                }
            }
        }
        let rc = if mel > self.room { dt / 0.05 } else { dt / 1.2 };
        self.room += (mel - self.room) * rc.min(1.0);
        let shut = (self.room * sm.duck * 1.6).min(1.0);
        let open = 14000.0f32.ln();
        let to = (low.min(4000.0) * 0.6).max(120.0).ln();
        let fc = if low < f32::MAX {
            (open + (to - open) * shut.sqrt()).exp()
        } else {
            14000.0
        };
        for f in self.bed_lp.iter_mut().chain(self.sh_lp.iter_mut()) {
            f.set(sr, fc, 0.55);
        }
        self.pad_age += dt;
        // The tail: the longest release, the hall, the ghost waiting.
        let mut tail = (v[VEIL_RELEASE].max(v[WRAITH_RELEASE]) * 0.001) * 2.5
            + v[SPACE_DECAY] * 0.001 * 1.4
            + v[BBD_TIME] * 0.001 * 8.0;
        if want_on(v[FREEZE]) {
            tail = tail.max(120.0);
        }
        if let Some(t) = self.ghost.next_in(self.now, sr) {
            tail = tail.max(t + 40.0);
        }
        if self.ghost.playing() {
            tail = tail.max(60.0);
        }
        self.tail_s = tail;
    }

    // ------------------------------------------------------------ audio

    fn segment(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        let n = out_l.len();
        let sr = self.sr;
        let sm = self.sm;
        for b in [
            &mut self.vl,
            &mut self.vr,
            &mut self.vm,
            &mut self.wl,
            &mut self.wr,
            &mut self.wm,
            &mut self.gl,
            &mut self.gr,
            &mut self.gm,
            &mut self.ph,
            &mut self.shl,
            &mut self.shr,
        ] {
            b[..n].fill(0.0);
        }
        let gain_v = sm.vd.powf(1.3);
        let gain_w = sm.wb.powf(0.8) * 2.2;
        let gain_g = gain_w * (0.3 + 0.7 * sm.gh) * 0.75;
        let gain_s = gain_v.max(0.2) * sm.sym * 1.4;
        let mut busy = false;
        for x in self.veil.iter_mut() {
            if x.live() {
                busy = true;
                x.render(
                    sr,
                    &self.vps,
                    gain_v,
                    &mut self.vl[..n],
                    &mut self.vr[..n],
                    &mut self.vm[..n],
                    &mut self.ph[..n],
                );
            }
        }
        for x in self.sym.iter_mut() {
            if x.live() {
                x.render(
                    sr,
                    &self.sps,
                    gain_s,
                    &mut self.vl[..n],
                    &mut self.vr[..n],
                    &mut self.vm[..n],
                    &mut self.ph[..n],
                );
            }
        }
        for x in self.wraith.iter_mut() {
            if x.live() {
                busy = true;
                x.render(
                    sr,
                    &self.wps,
                    gain_w,
                    &mut self.wl[..n],
                    &mut self.wr[..n],
                    &mut self.wm[..n],
                    &mut self.ph[..n],
                );
            }
        }
        for x in self.ghosts.iter_mut() {
            if x.live() {
                busy = true;
                x.render(
                    sr,
                    &self.gps,
                    gain_g,
                    &mut self.gl[..n],
                    &mut self.gr[..n],
                    &mut self.gm[..n],
                    &mut self.ph[..n],
                );
            }
        }
        // The shadow field.
        let sh_level = sm.sh.powf(1.2)
            * 0.9
            * (0.6 + 0.4 * sm.vd)
            * (1.0 - 0.6 * (self.room * sm.duck * 1.6).min(1.0));
        // The field follows how loud the voices are (their level at the
        // last control step), so it fades with a releasing note.
        let sounding = if busy {
            self.veil
                .iter()
                .chain(self.wraith.iter())
                .chain(self.ghosts.iter())
                .filter(|x| x.live())
                .map(|x| x.level)
                .sum::<f32>()
                / 0.02
        } else {
            0.0
        };
        self.shadow
            .render(sh_level, sounding, &mut self.shl[..n], &mut self.shr[..n]);
        let body = 1.0 - 0.45 * sm.sh;
        let drv = sm.drv;
        let dkind = (self.vals[DRIVE_TYPE] as usize).min(2);
        let ratio = (-(10.0 + 80.0 * self.vals[SINK_RATE] * 0.01) / 1200.0).exp2();
        let period = sr / (self.root_hz() * 2.0);
        let ret_sp = sm.sp.powf(0.9) * 1.3;
        let ret_bbd = sm.bbd_mix;
        let ret_crum = (sm.crum_mix + 0.5 * sm.rot).min(1.0);
        let wid = sm.width;
        let on = |b: u8| if self.stems & b != 0 { 1.0f32 } else { 0.0 };
        let (s_v, s_w, s_g, s_s, s_x) = (on(1), on(2), on(4), on(8), on(16));
        let gs_send = (sm.wsend_s + 0.4).min(1.0);
        let mut m = [0.0f32; 4];
        for i in 0..n {
            let ph = self.ph[i];
            let a = self.bed_lp[0].tick(self.vl[i]).0;
            let bed_l = self.bed_lp[2].tick(a).0;
            let a = self.bed_lp[1].tick(self.vr[i]).0;
            let bed_r = self.bed_lp[3].tick(a).0;
            let vl = self.drive_v.tick(0, bed_l + ph, drv, dkind) * body;
            let vr = self.drive_v.tick(1, bed_r + ph, drv, dkind) * body;
            let wl = self.drive_w.tick(0, self.wl[i], drv * 0.7, dkind) * body;
            let wr = self.drive_w.tick(1, self.wr[i], drv * 0.7, dkind) * body;
            let (gl, gr) = (self.gl[i] * body, self.gr[i] * body);
            let a = self.sh_lp[0].tick(self.shl[i]).0;
            let sl = self.sh_lp[2].tick(a).0;
            let a = self.sh_lp[1].tick(self.shr[i]).0;
            let sr2 = self.sh_lp[3].tick(a).0;
            let dk = self.duck.tick(sr, self.wm[i] * gain_w, sm.duck);
            // The sends.
            let sp_l = vl * sm.vsend_s + wl * sm.wsend_s + gl * gs_send + sl * 0.25;
            let sp_r = vr * sm.vsend_s + wr * sm.wsend_s + gr * gs_send + sr2 * 0.25;
            let dl_l = vl * sm.vsend_d + (wl + gl) * sm.wsend_d;
            let dl_r = vr * sm.vsend_d + (wr + gr) * sm.wsend_d;
            let (hl, hr) = self.space.tick(sp_l, sp_r, ratio);
            let (bl, br) = if ret_bbd > 0.001 || sm.bbd_fb > 0.0 {
                self.bbd.tick(
                    dl_l,
                    dl_r,
                    sm.bbd_t,
                    sm.bbd_fb.min(0.95),
                    sm.drag,
                    sm.tune,
                    period,
                    self.bbd_wow,
                )
            } else {
                (0.0, 0.0)
            };
            let (cl, cr) = if ret_crum > 0.001 {
                self.crumble
                    .tick(dl_l, dl_r, sm.crum_t, sm.crum_fb.min(0.95), sm.rot)
            } else {
                (0.0, 0.0)
            };
            let wet_l = (hl * ret_sp + bl * ret_bbd + cl * ret_crum) * dk;
            let wet_r = (hr * ret_sp + br * ret_bbd + cr * ret_crum) * dk;
            let mut yl = vl * s_v + wl * s_w + gl * s_g + sl * s_s + wet_l * s_x;
            let mut yr = vr * s_v + wr * s_w + gr * s_g + sr2 * s_s + wet_r * s_x;
            let (a, b) = self.rot.tick(yl, yr, sm.rot);
            yl = self.tone[0].tick(a);
            yr = self.tone[1].tick(b);
            // Width.
            let mid = 0.5 * (yl + yr);
            let side = 0.5 * (yl - yr) * wid;
            yl = mid + side;
            yr = mid - side;
            // No infrasound, then the level and the ceiling.
            let xl = self.hp[0][0].tick(yl);
            yl = self.hp[1][0].tick(xl);
            let xr = self.hp[0][1].tick(yr);
            yr = self.hp[1][1].tick(xr);
            // Below -200 dB is silence (tails end in true zeros).
            let gate = |y: f32| if y.abs() < 1e-10 { 0.0 } else { y };
            out_l[i] = gate(crate::dsp::ceiling(yl * sm.out));
            out_r[i] = gate(crate::dsp::ceiling(yr * sm.out));
            m[0] = m[0].max((vl + vr).abs() * 0.5);
            m[1] = m[1].max((wl + wr).abs() * 0.5);
            m[2] = m[2].max((sl + sr2).abs() * 0.5);
            m[3] = m[3].max((hl + hr).abs() * 0.5 * ret_sp);
        }
        for k in 0..4 {
            self.meter[k] = (self.meter[k] * 0.995).max(m[k]);
        }
    }

    /// One block. `values` are the host's; the engine's own changes stay
    /// until the host has them.
    pub fn process(
        &mut self,
        values: &[f32],
        _t: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        for i in 0..COUNT.min(values.len()) {
            let incoming = values[i];
            self.vals[i] = match self.ov[i] {
                Some((v, seen)) => {
                    if incoming == v || incoming != seen {
                        self.ov[i] = None;
                        incoming
                    } else {
                        v
                    }
                }
                None => incoming,
            };
        }
        let n = l.len().min(r.len());
        let mut i = 0;
        let mut ni = 0;
        while i < n {
            while ni < notes.len() && (notes[ni].offset as usize) <= i {
                let nt = notes[ni];
                self.note(&nt);
                ni += 1;
            }
            let phase = (self.now % CTRL as u64) as usize;
            if phase == 0 {
                self.control();
            }
            let mut seg = (CTRL - phase).min(n - i);
            if ni < notes.len() {
                let next = notes[ni].offset as usize;
                if next > i {
                    seg = seg.min(next - i);
                }
            }
            let seg = seg.max(1);
            let (sl, sr) = (&mut l[i..i + seg], &mut r[i..i + seg]);
            self.segment(sl, sr);
            i += seg;
            self.now += seg as u64;
        }
        // Notes past the block's end (none in practice).
        while ni < notes.len() {
            let nt = notes[ni];
            self.note(&nt);
            ni += 1;
        }
    }

    /// Take the parameter changes the engine made (for the host).
    pub fn take_sets(&mut self, mut f: impl FnMut(usize, f32)) {
        for k in 0..self.nsets {
            let (i, v) = self.sets[k];
            f(i, v);
        }
        self.nsets = 0;
    }

    /// Anything sounding (or waiting to)?
    pub fn sounding(&self) -> bool {
        self.veil
            .iter()
            .chain(self.wraith.iter())
            .chain(self.ghosts.iter())
            .any(|v| v.active)
    }
}

/// The voice for `key`: the one playing it, a free one, a released one,
/// else the oldest.
fn pick(voices: &[Voice], key: u8) -> usize {
    if let Some(i) = voices.iter().position(|v| v.active && v.key == key) {
        return i;
    }
    if let Some(i) = voices.iter().position(|v| !v.active) {
        return i;
    }
    if let Some(i) = voices
        .iter()
        .enumerate()
        .filter(|(_, v)| !v.gate)
        .min_by(|a, b| a.1.level.total_cmp(&b.1.level))
        .map(|x| x.0)
    {
        return i;
    }
    voices
        .iter()
        .enumerate()
        .min_by_key(|(_, v)| v.age)
        .map_or(0, |x| x.0)
}

/// How strongly two pitches relate (octaves, fifths, fourths), 0..1.
pub fn relation(a: f32, b: f32) -> f32 {
    if a <= 0.0 || b <= 0.0 {
        return 0.0;
    }
    let st = 12.0 * (a / b).log2();
    let oct = (st.abs() / 12.0).floor();
    let pc = st.rem_euclid(12.0);
    let mut best = 0.0f32;
    for (iv, w) in [(0.0, 1.0), (12.0, 1.0), (7.0, 0.6), (5.0, 0.35)] {
        let dev = (pc - iv).abs();
        let s = w * (-(dev * 100.0 / 25.0).powi(2)).exp();
        best = best.max(s);
    }
    best / (1.0 + 0.3 * oct)
}

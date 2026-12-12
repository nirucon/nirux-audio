//! The engine: note handling (mono, legato, paraphonic, poly with unison),
//! the arpeggiator's notes, the global LFO and the tempo sweep, the per
//! slice settings and the effects. Blocks are split at every note and
//! arpeggiator step, and into slices of at most `SLICE` samples.
use crate::arp::{Arp, ArpEvent};
use crate::dsp::{exp2, fract, hash, sin_t, ContourCoefs};
use crate::fx::{Effects, FxParams};
use crate::params::*;
use crate::voice::{Channel, Frame, Mods, OscSet, POOL, SLICE};
use niruaudio::dsp::{db_to_gain, time_coef};
use niruaudio::plugin::{Note, NoteKind, Transport};

/// The built-in step patterns (16 steps, 0..1) of the Steps sweep.
pub const PATTERN_STEPS: [[f32; 16]; 8] = [
    // Pulse 8
    [
        1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0,
    ],
    // Rise 16
    [
        0.0, 0.067, 0.133, 0.2, 0.267, 0.333, 0.4, 0.467, 0.533, 0.6, 0.667, 0.733, 0.8, 0.867,
        0.933, 1.0,
    ],
    // Gallop
    [
        1.0, 0.0, 0.7, 0.7, 1.0, 0.0, 0.7, 0.7, 1.0, 0.0, 0.7, 0.7, 1.0, 0.0, 0.7, 0.7,
    ],
    // Berlin
    [
        1.0, 0.3, 0.6, 0.3, 0.9, 0.3, 0.6, 0.2, 1.0, 0.3, 0.7, 0.3, 0.8, 0.4, 0.6, 0.2,
    ],
    // Ritual
    [
        1.0, 0.0, 0.0, 0.6, 0.0, 0.0, 0.8, 0.0, 1.0, 0.0, 0.4, 0.0, 0.7, 0.0, 0.5, 0.0,
    ],
    // Stutter
    [
        1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0,
    ],
    // Cascade
    [
        1.0, 0.86, 0.71, 0.57, 0.43, 0.29, 0.14, 0.0, 1.0, 0.86, 0.71, 0.57, 0.43, 0.29, 0.14, 0.0,
    ],
    // Heartbeat
    [
        1.0, 0.0, 0.7, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.7, 0.0, 0.0, 0.0, 0.0, 0.0,
    ],
];

/// The value of a sweep or LFO shape at `pos` cycles (bipolar). `shape`
/// uses the sweep's list; Steps and S&H take one value per whole cycle.
#[inline]
pub fn sweep_shape(shape: usize, pattern: usize, pos: f64) -> f32 {
    let p = pos.rem_euclid(1.0) as f32;
    let cycle = pos.floor() as i64;
    match shape {
        // Sine and triangle start at the bottom of their range.
        0 => -sin_t(p + 0.25),
        1 => {
            if p < 0.5 {
                4.0 * p - 1.0
            } else {
                3.0 - 4.0 * p
            }
        }
        2 => 2.0 * p - 1.0,
        3 => 1.0 - 2.0 * p,
        4 => {
            if p < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        5 => 2.0 * PATTERN_STEPS[pattern.min(7)][cycle.rem_euclid(16) as usize] - 1.0,
        6 => hash(cycle as u32 ^ 0x51ED),
        _ => {
            let a = hash(cycle as u32 ^ 0x51ED);
            let b = hash((cycle + 1) as u32 ^ 0x51ED);
            let t = p * p * (3.0 - 2.0 * p);
            a + (b - a) * t
        }
    }
}

/// LFO shapes (the LFO list) at `pos` cycles.
#[inline]
fn lfo_shape(shape: usize, pos: f64) -> f32 {
    let p = pos.rem_euclid(1.0) as f32;
    let cycle = pos.floor() as i64;
    match shape {
        0 => {
            if p < 0.25 {
                4.0 * p
            } else if p < 0.75 {
                2.0 - 4.0 * p
            } else {
                4.0 * p - 4.0
            }
        }
        1 => {
            if p < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        2 => 2.0 * p - 1.0,
        3 => 1.0 - 2.0 * p,
        4 => hash(cycle as u32 ^ 0x0A11),
        _ => {
            let a = hash(cycle as u32 ^ 0x0A11);
            let b = hash((cycle + 1) as u32 ^ 0x0A11);
            let t = p * p * (3.0 - 2.0 * p);
            a + (b - a) * t
        }
    }
}

pub struct Engine {
    sr: f32,
    pub chans: [Channel; POOL],
    pub sets: [OscSet; POOL],
    fx: Effects,
    pub arp: Arp,
    frame: Frame,
    mods: Mods,
    fxp: FxParams,
    /// Mono note stack, last note on top.
    stack: [u8; 16],
    stack_n: usize,
    keys_down: [bool; 128],
    sustain: bool,
    sustained: [bool; 128],
    bend: f32,
    bend_target: f32,
    wheel: f32,
    /// Absolute sample count.
    pub clock: u64,
    age: u64,
    lfo_pos: f64,
    lfo_sm: f32,
    pub sweep_pos: f64,
    sweep_sm: [f32; 2],
    /// The sweep position and value last rendered (display, tests).
    pub sweep_now: f64,
    pub sweep_value: f32,
    last_struct: (usize, usize, usize),
    last_arp: usize,
    last_latch: bool,
    /// The locked step last played (song position mode).
    arp_last_k: i64,
    arp_fresh: bool,
    pub tail_s: f32,
    pub last_reduction: f32,
    /// Notes started and ended (sample, key), for tests.
    #[cfg(test)]
    pub log: Vec<(u64, u8, bool)>,
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        Engine {
            sr,
            chans: std::array::from_fn(Channel::new),
            sets: std::array::from_fn(OscSet::new),
            fx: Effects::new(sr),
            arp: Arp::new(),
            frame: Frame::default(),
            mods: Mods::default(),
            fxp: FxParams::default(),
            stack: [0; 16],
            stack_n: 0,
            keys_down: [false; 128],
            sustain: false,
            sustained: [false; 128],
            bend: 0.0,
            bend_target: 0.0,
            wheel: 0.0,
            clock: 0,
            age: 0,
            lfo_pos: 0.0,
            lfo_sm: 0.0,
            sweep_pos: 0.0,
            sweep_sm: [-1.0; 2],
            sweep_now: 0.0,
            sweep_value: 0.0,
            last_struct: (usize::MAX, 0, 0),
            last_arp: 0,
            last_latch: false,
            arp_last_k: i64::MIN,
            arp_fresh: false,
            tail_s: 0.5,
            last_reduction: 0.0,
            #[cfg(test)]
            log: Vec::new(),
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    pub fn reset(&mut self) {
        for c in self.chans.iter_mut() {
            c.reset();
        }
        for s in self.sets.iter_mut() {
            s.active = false;
        }
        self.fx.reset();
        self.arp.reset();
        self.stack_n = 0;
        self.keys_down = [false; 128];
        self.sustained = [false; 128];
        self.sustain = false;
        self.arp_last_k = i64::MIN;
    }

    pub fn active_voices(&self) -> usize {
        self.chans.iter().filter(|c| c.active).count()
    }

    // -------------------------------------------------------- settings

    fn settings(&mut self, v: &[f32], bpm: f64) {
        let sr = self.sr;
        let os = if sr < 80000.0 { 2 } else { 1 };
        let f = &mut self.frame;
        f.sr = sr;
        f.os = os;
        f.fs_os = sr * os as f32;
        for o in 0..3 {
            let b = O1_WAVE + o * OSC_STRIDE;
            f.wave[o] = v[b] as usize;
            f.offset[o] = (v[b + 1] - 2.0) * 12.0 + v[b + 2];
            f.level[o] = (v[O1_LEVEL + o] * 0.01).powf(1.5) * 1.4;
        }
        f.noise = (v[NOISE_LEVEL] * 0.01).powf(1.5) * 2.0;
        f.pink = v[NOISE_COLOR] >= 0.5;
        f.o3_low = v[O3_LOW] >= 0.5;
        f.o3_kbd = v[O3_KBD] >= 0.5;
        f.feedback = v[FEEDBACK] * 0.01 * 0.9;
        f.cutoff_log = v[CUTOFF].max(10.0).log2();
        let e = v[EMPHASIS] * 0.01;
        f.k = 4.4 * e;
        f.comp = if v[BASS_COMP] >= 0.5 { 0.8 } else { 0.0 };
        f.two_pole = v[FILTER_MODE] >= 0.5;
        f.contour_oct = v[CONTOUR] * 0.01 * 5.0;
        f.key_track = KEY_TRACK_AMOUNT[(v[KEY_TRACK] as usize).min(3)];
        f.drive_in = exp2(v[DRIVE] * 0.01 * 4.0);
        f.drive_out = 1.0 / f.drive_in.powf(0.6);
        let dr = v[DECAY_REL] >= 0.5;
        let frel = if dr { v[F_DECAY] } else { v[F_RELEASE] };
        let arel = if dr { v[A_DECAY] } else { v[A_RELEASE] };
        f.fenv = ContourCoefs::new(sr, v[F_ATTACK], v[F_DECAY], v[F_SUSTAIN] * 0.01, frel);
        f.aenv = ContourCoefs::new(sr, v[A_ATTACK], v[A_DECAY], v[A_SUSTAIN] * 0.01, arel);
        f.vel_amp = v[VEL_AMP] * 0.01;
        f.vel_filter = v[VEL_FILTER] * 0.01;
        f.mod_src = (v[MOD_SRC] as usize).min(2);
        let w = v[MOD_WHEEL] * 0.01;
        let dm = 1.0 - w + w * self.wheel;
        let a = v[MOD_PITCH] * 0.01;
        f.m_pitch = 12.0 * a * a * dm;
        f.m_filter = 3.0 * v[MOD_FILTER] * 0.01 * dm;
        f.m_pw = 0.45 * v[MOD_PW] * 0.01 * dm;
        f.m_amp = v[MOD_AMP] * 0.01 * dm;
        f.sweep_oct = v[SWEEP_DEPTH] * 0.01 * 4.0;
        f.sweep_amp = v[SWEEP_AMP] * 0.01;
        f.stereo = v[SWEEP_PHASE] > 0.0 && v[SWEEP_DEPTH] != 0.0;
        f.vintage = v[VINTAGE] * 0.01;
        f.unison_gain = 1.0 / (Self::unison(v) as f32).sqrt();
        let bend_semis = BEND_SEMIS[(v[BEND_RANGE] as usize).min(7)];
        f.bend = self.bend * bend_semis;

        let p = &mut self.fxp;
        p.chorus = v[CHORUS_MODE] as usize;
        p.chorus_mix = v[CHORUS_MIX] * 0.01;
        p.delay_s = (DELAY_BEATS[(v[DELAY_TIME] as usize).min(9)] * 60.0 / bpm) as f32;
        p.delay_fb = v[DELAY_FEEDBACK] * 0.01;
        p.delay_mix = v[DELAY_MIX] * 0.01;
        p.hall = v[SPACE_MODE] >= 0.5;
        p.space_s = v[SPACE_DECAY] * 0.001;
        p.space_mix = v[SPACE_MIX] * 0.01;
        p.out_gain = db_to_gain(v[OUTPUT]);
        p.limiter = v[LIMITER] >= 0.5;
        self.tail_s = arel * 0.001 * 1.2 + 0.05 + Effects::tail_s(p);
    }

    // -------------------------------------------------------- notes

    fn unison(v: &[f32]) -> usize {
        (v[UNISON] as usize).min(3) + 1
    }

    fn voice_limit(v: &[f32]) -> usize {
        (v[VOICES] as usize).min(7) + 1
    }

    fn mode(v: &[f32]) -> usize {
        (v[VOICE_MODE] as usize).min(3)
    }

    fn layout(set: &mut OscSet, j: usize, u: usize, detune: f32) {
        if u <= 1 {
            set.detune = 0.0;
            set.pan = 0.0;
        } else {
            let o = 2.0 * j as f32 / (u - 1) as f32 - 1.0;
            set.detune = o * detune * 0.25;
            set.pan = o * 0.8;
        }
    }

    /// Start a voice note (after the arpeggiator).
    fn voice_on(&mut self, v: &[f32], key: u8, vel: f32) {
        #[cfg(test)]
        self.log.push((self.clock, key, true));
        self.age += 1;
        let age = self.age;
        let glide_ms = v[GLIDE];
        let always = v[GLIDE_MODE] >= 0.5;
        let detune = v[DETUNE] * 0.01;
        // A note after silence restarts the free-running sweep.
        if self.chans.iter().all(|c| !c.active || c.released) {
            self.sweep_pos = 0.0;
        }
        let k = key as f32;
        match Self::mode(v) {
            MODE_MONO | MODE_LEGATO => {
                let legato = Self::mode(v) == MODE_LEGATO;
                let was_empty = self.stack_n == 0;
                self.push(key);
                let glide = glide_ms > 0.0 && (always || !was_empty);
                let u = Self::unison(v);
                for c in 0..u {
                    let s = &mut self.sets[c];
                    let fresh = s.age == 0;
                    s.key = key;
                    s.target = k;
                    if !glide || fresh {
                        s.pitch = k;
                    }
                    s.active = true;
                    s.gate_on = true;
                    s.gate = 1.0;
                    s.age = age;
                    Self::layout(s, c, u, detune);
                    let ch = &mut self.chans[c];
                    ch.key = key;
                    ch.age = age;
                    if !legato || was_empty || ch.released {
                        ch.velocity = vel;
                        ch.trigger();
                    }
                }
            }
            MODE_PARA => {
                let cap = Self::voice_limit(v);
                // Sets still sounding from a released chord fade out.
                for s in self.sets.iter_mut() {
                    if s.active && !s.held {
                        s.gate_on = false;
                    }
                }
                let idx = (0..cap)
                    .find(|&i| self.sets[i].active && self.sets[i].key == key)
                    .or_else(|| (0..cap).find(|&i| !self.sets[i].active))
                    .or_else(|| (0..cap).find(|&i| !self.sets[i].gate_on))
                    .unwrap_or_else(|| (0..cap).min_by_key(|&i| self.sets[i].age).unwrap_or(0));
                let s = &mut self.sets[idx];
                if !s.active {
                    s.gate = 0.0;
                }
                s.key = key;
                s.target = k;
                s.pitch = k;
                s.active = true;
                s.gate_on = true;
                s.held = true;
                s.age = age;
                s.detune = 0.0;
                s.pan = 0.0;
                let ch = &mut self.chans[0];
                ch.key = key;
                ch.velocity = vel;
                ch.age = age;
                ch.trigger();
            }
            _ => {
                let u = Self::unison(v);
                let notes = (Self::voice_limit(v)).min(POOL / u).max(1);
                let cap = notes * u;
                let mut chosen = [usize::MAX; 4];
                for j in 0..u {
                    let taken = chosen;
                    let free = |i: usize| !taken.contains(&i);
                    let pick = (0..cap)
                        .filter(|&i| free(i))
                        .find(|&i| self.chans[i].active && self.chans[i].key == key)
                        .or_else(|| {
                            (0..cap)
                                .filter(|&i| free(i))
                                .find(|&i| !self.chans[i].active)
                        })
                        .or_else(|| {
                            (0..cap)
                                .filter(|&i| free(i) && self.chans[i].released)
                                .min_by(|&a, &b| {
                                    self.chans[a].level().total_cmp(&self.chans[b].level())
                                })
                        })
                        .or_else(|| {
                            (0..cap)
                                .filter(|&i| free(i))
                                .min_by_key(|&i| self.chans[i].age)
                        });
                    if let Some(p) = pick {
                        chosen[j] = p;
                    }
                }
                for (j, &c) in chosen.iter().enumerate().take(u) {
                    if c == usize::MAX {
                        continue;
                    }
                    let s = &mut self.sets[c];
                    s.key = key;
                    s.target = k;
                    if !(always && glide_ms > 0.0 && s.age != 0) {
                        s.pitch = k;
                    }
                    s.active = true;
                    s.gate_on = true;
                    s.gate = 1.0;
                    s.age = age;
                    Self::layout(s, j, u, detune);
                    let ch = &mut self.chans[c];
                    ch.key = key;
                    ch.velocity = vel;
                    ch.age = age;
                    ch.trigger();
                }
            }
        }
    }

    fn push(&mut self, key: u8) {
        self.remove(key);
        if self.stack_n == self.stack.len() {
            self.stack.copy_within(1.., 0);
            self.stack_n -= 1;
        }
        self.stack[self.stack_n] = key;
        self.stack_n += 1;
    }

    fn remove(&mut self, key: u8) -> bool {
        if let Some(i) = self.stack[..self.stack_n].iter().position(|&k| k == key) {
            self.stack.copy_within(i + 1..self.stack_n, i);
            self.stack_n -= 1;
            true
        } else {
            false
        }
    }

    fn voice_off(&mut self, v: &[f32], key: u8) {
        #[cfg(test)]
        self.log.push((self.clock, key, false));
        match Self::mode(v) {
            MODE_MONO | MODE_LEGATO => {
                let top = self.stack_n > 0 && self.stack[self.stack_n - 1] == key;
                if !self.remove(key) {
                    return;
                }
                let u = Self::unison(v);
                if self.stack_n == 0 {
                    for c in self.chans.iter_mut().take(u) {
                        c.release();
                    }
                } else if top {
                    let t = self.stack[self.stack_n - 1];
                    let glide = v[GLIDE] > 0.0;
                    for c in 0..u {
                        let s = &mut self.sets[c];
                        s.key = t;
                        s.target = t as f32;
                        if !glide {
                            s.pitch = t as f32;
                        }
                        self.chans[c].key = t;
                    }
                }
            }
            MODE_PARA => {
                let Some(i) = self
                    .sets
                    .iter()
                    .position(|s| s.active && s.held && s.key == key)
                else {
                    return;
                };
                self.sets[i].held = false;
                if self.sets.iter().any(|s| s.active && s.held) {
                    self.sets[i].gate_on = false;
                } else {
                    self.chans[0].release();
                }
            }
            _ => {
                for c in self.chans.iter_mut() {
                    if c.active && !c.released && c.key == key {
                        c.release();
                    }
                }
            }
        }
    }

    fn all_off(&mut self) {
        for c in self.chans.iter_mut() {
            if c.active {
                c.release();
            }
        }
        for s in self.sets.iter_mut() {
            s.held = false;
        }
        self.stack_n = 0;
        self.sustained = [false; 128];
    }

    fn key_on(&mut self, v: &[f32], key: u8, vel: f32) {
        let key = key.min(127);
        self.keys_down[key as usize] = true;
        self.sustained[key as usize] = false;
        if v[ARP_MODE] >= 0.5 {
            let latch = v[ARP_LATCH] >= 0.5 || self.sustain;
            let window = (0.03 * self.sr) as u64;
            if self.arp.press(key, vel, latch, self.clock, window) {
                self.arp_fresh = true;
            }
        } else {
            self.voice_on(v, key, vel);
        }
    }

    fn key_off(&mut self, v: &[f32], key: u8) {
        let key = key.min(127);
        self.keys_down[key as usize] = false;
        if v[ARP_MODE] >= 0.5 {
            let latch = v[ARP_LATCH] >= 0.5 || self.sustain;
            self.arp.release(key, latch);
            if self.arp.is_empty() {
                self.end_arp_note(v);
            }
        } else if self.sustain {
            self.sustained[key as usize] = true;
        } else {
            self.voice_off(v, key);
        }
    }

    fn end_arp_note(&mut self, v: &[f32]) {
        let mut ev = [None; 2];
        let mut n = 0;
        self.arp.end_gate(&mut |e| {
            ev[n.min(1)] = Some(e);
            n += 1;
        });
        self.apply_arp(v, &ev);
    }

    fn apply_arp(&mut self, v: &[f32], ev: &[Option<ArpEvent>]) {
        for e in ev.iter().flatten() {
            match *e {
                ArpEvent::On(k, vel) => self.voice_on(v, k, vel),
                ArpEvent::Off(k) => self.voice_off(v, k),
            }
        }
    }

    fn handle(&mut self, v: &[f32], nk: NoteKind) {
        match nk {
            NoteKind::On { key, velocity } => self.key_on(v, key, velocity.clamp(0.0, 1.0)),
            NoteKind::Off { key, .. } | NoteKind::Choke { key } => self.key_off(v, key),
            NoteKind::Bend(b) => self.bend_target = b.clamp(-1.0, 1.0),
            NoteKind::Cc(1, x) => self.wheel = x.clamp(0.0, 1.0),
            NoteKind::Cc(64, x) => {
                let down = x >= 0.5;
                if self.sustain && !down {
                    self.sustain = false;
                    if v[ARP_MODE] >= 0.5 {
                        if v[ARP_LATCH] < 0.5 {
                            self.arp.unlatch();
                            if self.arp.is_empty() {
                                self.end_arp_note(v);
                            }
                        }
                    } else {
                        for k in 0..128u8 {
                            if self.sustained[k as usize] && !self.keys_down[k as usize] {
                                self.sustained[k as usize] = false;
                                self.voice_off(v, k);
                            }
                        }
                    }
                }
                self.sustain = down;
            }
            NoteKind::AllOff { .. } => {
                self.arp.reset();
                self.keys_down = [false; 128];
                self.sustain = false;
                self.all_off();
            }
            _ => {}
        }
    }

    /// Structure changes (voice mode, unison, voice count, arpeggiator).
    fn structure(&mut self, v: &[f32]) {
        let s = (Self::mode(v), Self::unison(v), Self::voice_limit(v));
        if s != self.last_struct {
            if self.last_struct.0 != usize::MAX {
                self.all_off();
                for set in self.sets.iter_mut() {
                    set.gate_on = false;
                }
            }
            self.last_struct = s;
        }
        let arp = v[ARP_MODE] as usize;
        if (arp == 0) != (self.last_arp == 0) {
            if arp == 0 {
                // Off: end the arpeggio's note.
                self.end_arp_note(v);
                self.arp.reset();
            } else {
                // On: the keys that are down become the arpeggio.
                self.all_off();
                self.arp.reset();
                for k in 0..128u8 {
                    if self.keys_down[k as usize] {
                        let vel = self.arp.velocity;
                        if self.arp.press(k, vel, false, self.clock, 0) {
                            self.arp_fresh = true;
                        }
                    }
                }
            }
        }
        self.last_arp = arp;
        let latch = v[ARP_LATCH] >= 0.5;
        if self.last_latch && !latch {
            self.arp.unlatch();
            if self.arp.is_empty() {
                self.end_arp_note(v);
            }
        }
        self.last_latch = latch;
    }

    // -------------------------------------------------------- the arpeggiator

    /// Gate ends and steps due at `pos`; returns the next sample offset
    /// (from the block start) where something is due.
    fn arp_at(
        &mut self,
        v: &[f32],
        pos: usize,
        block_start: u64,
        beat: Option<(f64, f64)>,
        bps: f64,
    ) -> usize {
        if v[ARP_MODE] < 0.5 {
            return usize::MAX;
        }
        let now = block_start + pos as u64;
        if let Some(end) = self.arp.gate_end() {
            if end <= now {
                self.end_arp_note(v);
            }
        }
        let mode = v[ARP_MODE] as usize;
        let oct = (v[ARP_OCT] as usize).min(2) + 1;
        let gate = v[ARP_GATE] * 0.01;
        let step_beats = ARP_RATE_BEATS[(v[ARP_RATE] as usize).min(7)];
        let mut next = usize::MAX;
        if self.arp.replay {
            // The first step again, now with the whole chord; the gate
            // still ends where the first step's would have.
            let end = self.arp.gate_end();
            let mut ev = [None; 2];
            let mut n = 0;
            self.arp
                .fire(now, mode, oct, gate, step_beats / bps, &mut |e| {
                    ev[n.min(1)] = Some(e);
                    n += 1;
                });
            self.arp.set_gate_end(end);
            self.apply_arp(v, &ev);
        }
        match beat {
            Some((b0, bps)) => {
                // Locked to the song: step k at k steps from the start.
                let b = b0 + pos as f64 * bps;
                let k = (b / step_beats + 1e-9).floor() as i64;
                let t_k = (k as f64 * step_beats - b0) / bps;
                let since = pos as f64 - t_k;
                let tol = if self.arp_fresh {
                    (0.03 * self.sr as f64).min(0.25 * step_beats / bps)
                } else {
                    1.0
                };
                let step_len = step_beats / bps;
                if !self.arp.is_empty() && k != self.arp_last_k && since < tol {
                    let mut ev = [None; 2];
                    let mut n = 0;
                    self.arp.fire(now, mode, oct, gate, step_len, &mut |e| {
                        ev[n.min(1)] = Some(e);
                        n += 1;
                    });
                    self.arp_last_k = k;
                    self.arp_fresh = false;
                    self.apply_arp(v, &ev);
                }
                let t_next = ((k + 1) as f64 * step_beats - b0) / bps;
                next = (t_next.ceil().max(pos as f64 + 1.0)) as usize;
            }
            None => {
                let step_len = step_beats / bps;
                if !self.arp.is_empty() && self.arp.running && now >= self.arp.next_free() {
                    let mut ev = [None; 2];
                    let mut n = 0;
                    self.arp.fire(now, mode, oct, gate, step_len, &mut |e| {
                        ev[n.min(1)] = Some(e);
                        n += 1;
                    });
                    self.arp_fresh = false;
                    self.apply_arp(v, &ev);
                }
                if !self.arp.is_empty() {
                    let nf = self.arp.next_free();
                    if nf > now {
                        next = (nf - block_start) as usize;
                    }
                }
            }
        }
        if let Some(end) = self.arp.gate_end() {
            if end > now && end != u64::MAX {
                next = next.min((end - block_start) as usize);
            }
        }
        next
    }

    // -------------------------------------------------------- modulation

    fn modulation(
        &mut self,
        v: &[f32],
        pos: usize,
        len: usize,
        beat: Option<(f64, f64)>,
        bps: f64,
    ) {
        let sr = self.sr as f64;
        // LFO
        let shape = (v[LFO_SHAPE] as usize).min(5);
        let sync = v[LFO_SYNC] as usize;
        let lfo_a = time_coef(self.sr, 1.0);
        for i in 0..len {
            let p = if sync > 0 {
                let l = NOTE_LENGTHS[sync - 1].1;
                match beat {
                    Some((b0, bps)) => (b0 + (pos + i) as f64 * bps) / l,
                    None => {
                        self.lfo_pos += bps / l;
                        self.lfo_pos
                    }
                }
            } else {
                self.lfo_pos += v[LFO_RATE] as f64 / sr;
                self.lfo_pos
            };
            if beat.is_some() && sync > 0 {
                self.lfo_pos = p;
            }
            let x = lfo_shape(shape, p);
            self.lfo_sm += (x - self.lfo_sm) * lfo_a;
            self.mods.lfo[i] = self.lfo_sm;
        }
        if self.lfo_pos > 1e9 {
            self.lfo_pos = self.lfo_pos.fract();
        }
        // Sweep
        let shape = (v[SWEEP_SHAPE] as usize).min(7);
        let pattern = (v[SWEEP_PATTERN] as usize).min(7);
        let rate = v[SWEEP_RATE] as usize;
        let offset = v[SWEEP_PHASE] as f64 * 0.01 * 0.5;
        let (inc, cycle_s, lock) = if rate == 0 {
            let hz = v[SWEEP_FREE].max(0.001) as f64;
            (hz / sr, 1.0 / hz, None)
        } else {
            let l = NOTE_LENGTHS[rate - 1].1;
            (bps / l, l / (bps * sr), beat.map(|(b0, bps)| (b0, bps, l)))
        };
        let sm = v[SWEEP_SMOOTH] * 0.01;
        let tau_ms = (sm * sm * 0.5 * cycle_s as f32 * 1000.0).max(1.5);
        let a = time_coef(self.sr, tau_ms);
        let amp = v[SWEEP_AMP] * 0.01;
        for i in 0..len {
            let p = match lock {
                Some((b0, bps, l)) => {
                    let p = (b0 + (pos + i) as f64 * bps) / l;
                    self.sweep_pos = p;
                    p
                }
                None => {
                    self.sweep_pos += inc;
                    self.sweep_pos
                }
            };
            for c in 0..2 {
                let x = sweep_shape(shape, pattern, p + if c == 1 { offset } else { 0.0 });
                self.sweep_sm[c] += (x - self.sweep_sm[c]) * a;
                let y = self.sweep_sm[c];
                self.mods.sweep[c][i] = y;
                self.mods.gain[c][i] = 1.0 - amp * (1.0 - 0.5 * (y + 1.0));
            }
        }
        if self.sweep_pos > 1e9 {
            self.sweep_pos = self.sweep_pos.fract();
        }
        self.sweep_now = self.sweep_pos;
        self.sweep_value = self.sweep_sm[0];
    }

    // -------------------------------------------------------- process

    pub fn process(
        &mut self,
        v: &[f32],
        t: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        let bpm = t.bpm().clamp(10.0, 999.0);
        let bps = bpm / 60.0 / self.sr as f64;
        let beat = match (t.playing, t.beats) {
            (true, Some(b)) => Some((b, bps)),
            _ => None,
        };
        self.structure(v);
        self.settings(v, bpm);
        let block_start = self.clock;
        let mut pos = 0;
        let mut ni = 0;
        while pos < n {
            while ni < notes.len() && (notes[ni].offset as usize) <= pos {
                self.handle(v, notes[ni].kind);
                ni += 1;
            }
            let arp_next = self.arp_at(v, pos, block_start, beat, bps);
            let mut end = (pos + SLICE).min(n);
            if ni < notes.len() {
                end = end.min((notes[ni].offset as usize).max(pos + 1));
            }
            if arp_next > pos {
                end = end.min(arp_next);
            }
            let len = end - pos;
            // Bend glides over a few milliseconds; the wheel sets depths.
            let ba = 1.0 - (-(len as f32) / (0.004 * self.sr)).exp();
            self.bend += (self.bend_target - self.bend) * ba;
            let w = v[MOD_WHEEL] * 0.01;
            let dm = 1.0 - w + w * self.wheel;
            let a = v[MOD_PITCH] * 0.01;
            self.frame.m_pitch = 12.0 * a * a * dm;
            self.frame.m_filter = 3.0 * v[MOD_FILTER] * 0.01 * dm;
            self.frame.m_pw = 0.45 * v[MOD_PW] * 0.01 * dm;
            self.frame.m_amp = v[MOD_AMP] * 0.01 * dm;
            self.frame.bend = self.bend * BEND_SEMIS[(v[BEND_RANGE] as usize).min(7)];
            let g = v[GLIDE];
            self.frame.glide_a = if g <= 0.0 {
                1.0
            } else {
                1.0 - (-(len as f32) / (g * 0.001 / 3.0 * self.sr)).exp()
            };
            self.modulation(v, pos, len, beat, bps);
            let para = Self::mode(v) == MODE_PARA;
            let (lo, ro) = (&mut l[pos..end], &mut r[pos..end]);
            for c in 0..POOL {
                if !self.chans[c].active {
                    continue;
                }
                if para && c == 0 {
                    self.chans[0].render(&self.frame, &self.mods, &mut self.sets, len, lo, ro);
                    if !self.chans[0].active {
                        for s in self.sets.iter_mut() {
                            s.active = false;
                            s.held = false;
                        }
                    }
                } else {
                    self.chans[c].render(
                        &self.frame,
                        &self.mods,
                        &mut self.sets[c..c + 1],
                        len,
                        lo,
                        ro,
                    );
                    if !self.chans[c].active {
                        self.sets[c].active = false;
                    }
                }
            }
            self.clock += len as u64;
            pos = end;
        }
        // Notes past the end (should not happen): handle them now.
        while ni < notes.len() {
            self.handle(v, notes[ni].kind);
            ni += 1;
        }
        self.fx.process(&self.fxp, &mut l[..n], &mut r[..n]);
        self.last_reduction = self.fx.take_reduction();
    }

    /// The cutoff (log2 Hz) of the newest sounding voice, for the display.
    pub fn cutoff_now(&self) -> Option<f32> {
        self.chans
            .iter()
            .filter(|c| c.active)
            .max_by_key(|c| c.age)
            .map(|c| c.cutoff_now)
    }

    /// The sweep position within its cycle (0..1).
    pub fn sweep_phase(&self) -> f32 {
        fract(self.sweep_now.rem_euclid(1.0) as f32)
    }
}

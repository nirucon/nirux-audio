//! The engine: notes and pedals to voices and the organ, then the effects.
use crate::fx::Fx;
use crate::organ::Organ;
use crate::params::*;
use crate::piano::{self, Link, Set};
use crate::voice::{NoteSetup, SmpCtx, Voice};
use niruaudio::plugin::{Note, NoteKind, Transport};
use std::sync::Arc;

/// Voices in the pool: the polyphony limit plus room for fading ones.
pub const POOL: usize = 80;
/// Control rate.
pub const TICK: usize = 32;
/// Fade of a stolen voice.
pub const STEAL_S: f32 = 0.012;

pub struct Engine {
    sr: f32,
    pub voices: Vec<Voice>,
    pub organ: Organ,
    pub fx: Fx,
    order: u64,
    tick: usize,
    pub sustain: f32,
    sustain_s: f32,
    pub sostenuto: bool,
    pub soft: f32,
    bend: f32,
    pub mod_wheel: f32,
    pitch: f32,
    pub last_vel: f32,
    engine: usize,
    seed: u32,
    bl: [f32; TICK],
    br: [f32; TICK],
    bm: [f32; TICK],
    bo: [f32; TICK],
    pub keys_down: [bool; 128],
    /// The sampled grand's worker link (none in plain tests).
    link: Option<Arc<Link>>,
    set: Option<&'static Set>,
    offline: bool,
    /// An offline render already waited for the samples (once is enough).
    waited: bool,
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        Engine {
            sr,
            voices: (0..POOL).map(|_| Voice::new(sr)).collect(),
            organ: Organ::new(sr),
            fx: Fx::new(sr),
            order: 0,
            tick: 0,
            sustain: 0.0,
            sustain_s: 0.0,
            sostenuto: false,
            soft: 0.0,
            bend: 0.0,
            mod_wheel: 0.0,
            pitch: 1.0,
            last_vel: 0.0,
            engine: usize::MAX,
            seed: 1,
            bl: [0.0; TICK],
            br: [0.0; TICK],
            bm: [0.0; TICK],
            bo: [0.0; TICK],
            keys_down: [false; 128],
            link: None,
            set: None,
            offline: false,
            waited: false,
        }
    }

    /// Connect the sampled grand's worker (its pool has a slot per voice).
    pub fn attach(&mut self, link: Arc<Link>) {
        self.set = link.set();
        self.link = Some(link);
    }

    pub fn link(&self) -> Option<&Arc<Link>> {
        self.link.as_ref()
    }

    /// The sampled grand's set, when loaded.
    pub fn samples(&self) -> Option<&'static Set> {
        self.set
    }

    /// The worker's state for the screen (`piano::ST_*`).
    pub fn sample_status(&self) -> u8 {
        self.link
            .as_ref()
            .map(|l| l.status())
            .unwrap_or(piano::ST_MISSING)
    }

    fn stop_streams(&mut self) {
        if let Some(l) = &self.link {
            for (i, vo) in self.voices.iter_mut().enumerate() {
                if vo.smp.is_streaming() && !vo.active {
                    vo.smp.stop(&l.pool, i);
                }
            }
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            v.active = false;
        }
        self.stop_streams();
        self.organ.reset();
        self.fx.reset();
        self.tick = 0;
        self.sustain = 0.0;
        self.sustain_s = 0.0;
        self.sostenuto = false;
        self.soft = 0.0;
        self.bend = 0.0;
        self.mod_wheel = 0.0;
        self.keys_down = [false; 128];
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active && !v.fading).count()
    }

    pub fn busy(&self) -> bool {
        self.voices.iter().any(|v| v.active) || self.organ.busy()
    }

    fn setup(&mut self, v: &[f32]) -> NoteSetup {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        NoteSetup {
            sr: self.sr,
            a4: v[TUNE],
            stretch: v[STRETCH] * 0.01,
            hammer: v[HAMMER] * 0.01,
            felt: v[FELT] * 0.01,
            unison: v[UNISON] * 0.01,
            decay: v[DECAY] * 0.01,
            soft: self.soft,
            bark: v[BARK] * 0.01,
            bell: v[BELL] * 0.01,
            wow: v[TAPE_WOW] * 0.01,
            release_noise: v[RELEASE_NOISE] * 0.01,
            pitch: self.pitch,
            seed: self.seed,
        }
    }

    /// Velocity through the curve, and the level it gives.
    pub fn velocity(v: &[f32], vel: f32) -> (f32, f32) {
        let curve = v[VEL_CURVE] * 0.01;
        let c = vel.clamp(0.0, 1.0).powf(2f32.powf(curve * 1.2));
        let range = v[DYNAMICS] * 0.01 * 36.0;
        let level = 10f32.powf((c - 1.0) * range / 20.0);
        (c, level)
    }

    fn note_on(&mut self, v: &[f32], key: u8, vel: f32) {
        let engine = (v[INSTRUMENT] as usize).min(INSTRUMENTS.len() - 1);
        self.keys_down[key as usize] = true;
        let (c, mut level) = Self::velocity(v, vel);
        self.last_vel = c;
        if engine == ORGAN {
            self.organ.note_on(key, v);
            return;
        }
        if self.soft > 0.0 {
            level *= 1.0 - 0.3 * self.soft;
        }
        // The same key again: the old note gives way quickly.
        for vo in self.voices.iter_mut() {
            if vo.active && vo.key == key && !vo.fading {
                vo.fade_out(if vo.is_tape() { 0.03 } else { 0.06 });
            }
        }
        let limit = POLY_NUMBERS[(v[POLYPHONY] as usize).min(POLY_NUMBERS.len() - 1)];
        while self.active_voices() >= limit {
            // Steal: released notes first, then the oldest.
            let victim = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, x)| x.active && !x.fading)
                .min_by_key(|(_, x)| (x.held || x.sost, x.order))
                .map(|(i, _)| i);
            match victim {
                Some(i) => self.voices[i].fade_out(STEAL_S),
                None => break,
            }
        }
        let slot = match self.voices.iter().position(|x| !x.active) {
            Some(i) => i,
            None => {
                // Every slot fades: take the one closest to silence.
                let mut best = 0;
                let mut age = 0;
                for (i, x) in self.voices.iter().enumerate() {
                    if x.age >= age {
                        age = x.age;
                        best = i;
                    }
                }
                best
            }
        };
        let s = self.setup(v);
        self.order += 1;
        let ctx = SmpCtx {
            set: self.set,
            pool: self.link.as_deref().map(|l| &l.pool),
            slot,
            offline: self.offline,
        };
        let vo = &mut self.voices[slot];
        vo.start(engine, key, c, level, &s, &ctx);
        vo.order = self.order;
    }

    fn note_off(&mut self, v: &[f32], key: u8) {
        self.keys_down[key as usize] = false;
        self.organ.note_off(key, self.sustain >= 0.5, v);
        let ped = self.sustain;
        for vo in self.voices.iter_mut() {
            if vo.active && vo.key == key && vo.held {
                vo.held = false;
                if !vo.sost {
                    vo.release(ped);
                }
            }
        }
    }

    fn all_off(&mut self, v: &[f32]) {
        for vo in self.voices.iter_mut() {
            if vo.active {
                vo.held = false;
                vo.sost = false;
                vo.fade_out(0.05);
            }
        }
        self.organ.all_off(v);
        self.fx.all_off();
        self.keys_down = [false; 128];
        self.sustain = 0.0;
        self.sostenuto = false;
    }

    fn handle(&mut self, v: &[f32], note: &Note) {
        match note.kind {
            NoteKind::Pressure(_) | NoteKind::PolyPressure { .. } | NoteKind::Program(_) => {}
            NoteKind::On { key, velocity } => self.note_on(v, key, velocity),
            NoteKind::Off { key, .. } => self.note_off(v, key),
            NoteKind::Choke { key } => {
                for vo in self.voices.iter_mut() {
                    if vo.active && vo.key == key {
                        vo.fade_out(STEAL_S);
                    }
                }
                self.keys_down[key as usize] = false;
                self.organ.note_off(key, false, v);
            }
            NoteKind::Bend(b) => self.bend = b.clamp(-1.0, 1.0),
            NoteKind::Cc(64, x) => {
                let was = self.sustain;
                self.sustain = x;
                if was >= 0.5 && x < 0.5 {
                    self.organ.pedal_up(v);
                }
            }
            NoteKind::Cc(66, x) => {
                let on = x >= 0.5;
                if on && !self.sostenuto {
                    for vo in self.voices.iter_mut() {
                        if vo.active && vo.held {
                            vo.sost = true;
                        }
                    }
                } else if !on && self.sostenuto {
                    let ped = self.sustain;
                    for vo in self.voices.iter_mut() {
                        if vo.active && vo.sost {
                            vo.sost = false;
                            if !vo.held {
                                vo.release(ped);
                            }
                        }
                    }
                }
                self.sostenuto = on;
            }
            NoteKind::Cc(67, x) => self.soft = x,
            NoteKind::Cc(1, x) => self.mod_wheel = x,
            NoteKind::Cc(..) => {}
            NoteKind::AllOff { .. } => self.all_off(v),
        }
    }

    fn control(&mut self, v: &[f32], t: &Transport) {
        let engine = (v[INSTRUMENT] as usize).min(INSTRUMENTS.len() - 1);
        self.offline = t.offline;
        if let Some(l) = &self.link {
            l.want(engine == SAMPLED);
            if self.set.is_none() {
                if engine == SAMPLED && t.offline && !self.waited {
                    self.waited = true;
                    // Rendering faster than real time: the samples first.
                    let t0 = std::time::Instant::now();
                    while l.set().is_none()
                        && matches!(l.status(), piano::ST_IDLE | piano::ST_LOADING)
                        && t0.elapsed() < std::time::Duration::from_secs(60)
                    {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                self.set = l.set();
            }
        }
        if engine != self.engine {
            if self.engine != usize::MAX {
                // Switching: what sounds fades out quickly.
                for vo in self.voices.iter_mut() {
                    if vo.active && vo.engine != engine {
                        vo.fade_out(0.03);
                    }
                }
                if engine != ORGAN {
                    self.organ.all_off(v);
                }
            }
            self.engine = engine;
        }
        let range = BEND_SEMIS[(v[BEND_RANGE] as usize).min(BEND_SEMIS.len() - 1)];
        self.pitch = (self.bend * range / 12.0).exp2();
        self.organ.retune(v[TUNE], self.pitch);
        // Pedal moves (half pedal too) reach the released notes.
        if (self.sustain - self.sustain_s).abs() > 0.01 {
            self.sustain_s = self.sustain;
            let ped = self.sustain;
            for vo in self.voices.iter_mut() {
                if vo.active && !vo.held && !vo.sost && !vo.fading {
                    vo.apply_damper(ped);
                }
            }
        }
        let limit = v[TAPE_LIMIT] >= 0.5;
        let pitch = self.pitch;
        for vo in self.voices.iter_mut() {
            if vo.active {
                vo.control(TICK, pitch, limit);
            }
        }
        let sampled = engine == SAMPLED && self.set.is_some();
        self.fx.control(v, t, TICK, self.mod_wheel, sampled);
    }

    pub fn process(
        &mut self,
        v: &[f32],
        t: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        let mut pos = 0;
        let mut ni = 0;
        while pos < n {
            while ni < notes.len() && (notes[ni].offset as usize) <= pos {
                let note = notes[ni];
                self.handle(v, &note);
                ni += 1;
            }
            if self.tick == 0 {
                let mut tt = *t;
                if let Some(b) = t.beats {
                    tt.beats = Some(b + pos as f64 / self.sr as f64 * t.bpm() / 60.0);
                }
                self.control(v, &tt);
                self.tick = TICK;
            }
            let mut seg = self.tick.min(n - pos);
            if ni < notes.len() {
                seg = seg.min((notes[ni].offset as usize).max(pos + 1) - pos);
            }
            self.bl[..seg].fill(0.0);
            self.br[..seg].fill(0.0);
            self.bm[..seg].fill(0.0);
            self.bo[..seg].fill(0.0);
            let pool = self.link.as_deref().map(|l| &l.pool);
            for (i, vo) in self.voices.iter_mut().enumerate() {
                if vo.active {
                    let ctx = SmpCtx {
                        set: self.set,
                        pool,
                        slot: i,
                        offline: self.offline,
                    };
                    vo.render(&mut self.bl, &mut self.br, &mut self.bm, seg, &ctx);
                }
                if !vo.active && vo.smp.is_streaming() {
                    if let Some(p) = pool {
                        vo.smp.stop(p, i);
                    }
                }
            }
            self.organ.render(v, &mut self.bo, seg);
            let ol = &mut l[pos..pos + seg];
            let or = &mut r[pos..pos + seg];
            for i in 0..seg {
                let m = self.bm[i] + self.bo[i];
                ol[i] = m;
                or[i] = m;
            }
            let active = self.voices.iter().any(|x| x.active) || self.organ.sounding > 0;
            self.fx.process(
                v,
                t,
                self.sustain,
                active,
                &self.bl[..seg],
                &self.br[..seg],
                ol,
                or,
                seg,
            );
            self.tick -= seg;
            pos += seg;
        }
        // Make sure nothing that is not a number leaves the engine.
        for x in l.iter_mut().chain(r.iter_mut()) {
            if !x.is_finite() {
                *x = 0.0;
            }
        }
    }
}

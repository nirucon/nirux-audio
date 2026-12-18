//! The engine: notes to voices (poly, mono, legato, hold, the sustain
//! pedal), global LFOs, the parameter frame, voice stealing with a fast
//! fade, click-free structural changes and the effects.
// Parallel per-slot arrays read best with an index.
#![allow(clippy::needless_range_loop)]
use super::arp::{self, Arp, Out, Outs};
use super::dsp::{lfo_hz, EnvCoefs, Lfo};
use super::fx::{Effects, FxParams};
use super::params::*;
use super::sweep::{self, Sweep};
use super::tables::Tables;
use super::voice::*;
use crate::dsp::db_to_gain;
use crate::plugin::{Note, NoteKind, Transport};

/// Physical voices: the most a patch can play plus a few that may still be
/// fading out after being stolen.
pub const POOL: usize = 20;
/// The fade of a stolen or choked voice (ms).
pub const STEAL_MS: f32 = 4.0;
/// The fade around a change of wave, filter type or unison (ms each way).
const DIP_MS: f32 = 3.0;

/// The parameters whose change rebuilds a voice's signal path.
const STRUCTURE: [usize; 11] = [
    O1_WAVE,
    O1_UNISON,
    O2_WAVE,
    O2_UNISON,
    O3_WAVE,
    O3_UNISON,
    F1_TYPE,
    F2_TYPE,
    FILTER_ROUTE,
    SUB_MODE,
    FM_SOURCE,
];

pub const MODE_POLY: usize = 0;
pub const MODE_MONO: usize = 1;
pub const MODE_LEGATO: usize = 2;

pub struct Synth {
    sr: f32,
    tables: &'static Tables,
    pub voices: Vec<Voice>,
    pub frame: Frame,
    /// The values of `STRUCTURE` the voices run with.
    applied: [f32; STRUCTURE.len()],
    /// What `update` last ran from (the values' bits, the structure, the
    /// tempo and the rate): the same inputs give the same settings, so it
    /// runs again only when one of them moved.
    upd_v: Vec<u32>,
    upd_key: Option<([f32; STRUCTURE.len()], f64, f32)>,
    primed: bool,
    dip: f32,
    dip_dir: f32,
    dip_step: f32,
    held: [bool; 128],
    stack: [u8; 32],
    stack_len: usize,
    pedal: bool,
    hold: bool,
    mode: usize,
    limit: usize,
    mono: Option<usize>,
    bend: f32,
    bend_s: f32,
    wheel: f32,
    wheel_s: f32,
    glfo: [Lfo; 3],
    counter: u64,
    seed: u32,
    fx: Effects,
    fxp: FxParams,
    /// The sweep filter between the voices and the effects.
    pub sweep: Sweep,
    pub swp: sweep::Settings,
    /// Seconds the sound lasts after the last note ends.
    pub tail_s: f32,
    /// The limiter's deepest reduction in the last block (dB).
    pub last_reduction: f32,
    /// The arpeggiator and step sequencer, its mode in the last block and
    /// the pattern (the plugin copies `Shared::data` here every block).
    pub arp: Arp,
    arp_mode: usize,
    pub pattern: [u32; arp::STEPS],
    /// Samples rendered before this block.
    clock: u64,
    /// Tests: every note the arpeggiator played, with its sample.
    #[cfg(any(test, feature = "engine-tests"))]
    pub arp_log: Vec<(u64, Out)>,
}

impl Synth {
    pub fn new(sr: f32) -> Self {
        let sr = sr.clamp(8000.0, 384_000.0);
        Synth {
            sr,
            tables: Tables::get(),
            voices: (0..POOL)
                .map(|i| Voice::new(0x1234_5677 + i as u32 * 7919))
                .collect(),
            frame: Frame::default(),
            applied: [0.0; STRUCTURE.len()],
            upd_v: Vec::with_capacity(COUNT),
            upd_key: None,
            primed: false,
            dip: 1.0,
            dip_dir: 0.0,
            dip_step: 1.0 / (DIP_MS * 0.001 * sr),
            held: [false; 128],
            stack: [0; 32],
            stack_len: 0,
            pedal: false,
            hold: false,
            mode: MODE_POLY,
            limit: 8,
            mono: None,
            bend: 0.0,
            bend_s: 0.0,
            wheel: 0.0,
            wheel_s: 0.0,
            glfo: [Lfo::new(91), Lfo::new(92), Lfo::new(93)],
            counter: 0,
            seed: 0xC0FF_EE11,
            fx: Effects::new(sr),
            fxp: FxParams::default(),
            sweep: Sweep::new(sr),
            swp: sweep::Settings::default(),
            tail_s: 0.0,
            last_reduction: 0.0,
            arp: Arp::new(),
            arp_mode: arp::OFF,
            pattern: [0; arp::STEPS],
            clock: 0,
            #[cfg(any(test, feature = "engine-tests"))]
            arp_log: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            v.active = false;
            v.dying = false;
        }
        self.held = [false; 128];
        self.stack_len = 0;
        self.pedal = false;
        self.mono = None;
        self.dip = 1.0;
        self.dip_dir = 0.0;
        self.fx.reset();
        self.sweep.reset();
        self.arp.reset();
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active && !v.dying).count()
    }

    pub fn take_reduction(&mut self) -> f32 {
        self.fx.take_reduction()
    }

    fn next_seed(&mut self) -> u32 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.seed
    }

    /// Fill the frame with everything that only changes with the values.
    fn update(&mut self, v: &[f32], t: &Transport) {
        // Bitwise the same inputs: everything below would come out the same.
        let key = (self.applied, t.bpm(), self.sr);
        let same_key = self.upd_key.is_some_and(|k| {
            k.0.map(f32::to_bits) == key.0.map(f32::to_bits)
                && k.1.to_bits() == key.1.to_bits()
                && k.2.to_bits() == key.2.to_bits()
        });
        if same_key
            && self.upd_v.len() == v.len()
            && self.upd_v.iter().zip(v).all(|(a, b)| *a == b.to_bits())
        {
            return;
        }
        self.upd_key = Some(key);
        self.upd_v.clear();
        self.upd_v.extend(v.iter().map(|x| x.to_bits()));
        self.update_now(v, t);
    }

    fn update_now(&mut self, v: &[f32], t: &Transport) {
        let sr = self.sr;
        let f = &mut self.frame;
        f.sr = sr;
        f.inv_sr = 1.0 / sr;
        f.alias_limit = sr - (0.42 * sr).min(18000.0);
        let spread = v[SPREAD] * 0.01;
        for i in 0..3 {
            let b = O1_WAVE + i * OSC_STRIDE;
            let o = &mut f.osc[i];
            o.wave = self.applied[i * 2] as usize;
            o.uni = UNI_COUNTS[(self.applied[i * 2 + 1] as usize).min(UNI_COUNTS.len() - 1)];
            o.shape = v[b + 1] * 0.01;
            o.offset = (v[b + 2] - 3.0) * 12.0 + v[b + 3].round() + v[b + 4] * 0.01;
            o.level = v[b + 5] * 0.01;
            o.detune = v[b + 7] * 0.01;
            let n = o.uni;
            let norm = 1.0 / (n as f32).sqrt();
            for j in 0..MAX_UNI {
                let u = if n > 1 && j < n {
                    // Slightly uneven spacing keeps unison from phasing in step.
                    let x = j as f32 / (n - 1) as f32 * 2.0 - 1.0;
                    x * (1.0 - 0.06 * (j % 2) as f32)
                } else {
                    0.0
                };
                o.spread[j] = u;
                let p = (u * spread).clamp(-1.0, 1.0);
                o.pan[j] = ((1.0 - p).sqrt() * norm, (1.0 + p).sqrt() * norm);
            }
        }
        f.fm_amount = v[FM_AMOUNT] * 0.01;
        f.fm_src = 1 + self.applied[10] as usize;
        f.sub_level = v[SUB_LEVEL] * 0.01;
        let sm = self.applied[9] as usize;
        f.sub_oct = if sm % 2 == 0 { -12.0 } else { -24.0 };
        f.sub_square = sm >= 2;
        f.noise_level = v[NOISE_LEVEL] * 0.01;
        let nc = (100.0 * (v[NOISE_COLOR] * 0.01 * 7.7).exp2()).min(0.45 * sr);
        f.noise_a = 1.0 - (-std::f32::consts::TAU * nc / sr).exp();
        // Darker noise has less level; make up about half of it.
        f.noise_gain = (0.5 * sr / nc).powf(0.25).min(6.0);
        for k in 0..2 {
            let b = F1_TYPE + k * FILTER_STRIDE;
            f.ftype[k] = self.applied[6 + k] as usize;
            f.cutoff_oct[k] = v[b + 1].max(20.0).log2();
            f.reso[k] = v[b + 2] * 0.01;
            f.drive[k] = v[b + 3] * 0.01;
            f.key[k] = v[b + 4] * 0.01;
            f.fenv[k] = v[b + 5] * 0.01;
        }
        f.parallel = self.applied[8] >= 0.5;
        f.vowel = v[VOWEL] * 0.01;
        for k in 0..3 {
            let b = AMP_ATTACK + k * ENV_STRIDE;
            f.env[k] = EnvCoefs::new(
                sr,
                v[b],
                v[b + 1],
                v[b + 2] * 0.01,
                v[b + 3],
                v[b + 4] * 0.01,
            );
        }
        let bpm = t.bpm();
        for k in 0..3 {
            let b = LFO1_SHAPE + k * LFO_STRIDE;
            f.lfo_shape[k] = v[b] as usize;
            f.lfo_hz[k] = lfo_hz(v[b + 1], v[b + 2] as usize, bpm);
            f.lfo_sync[k] = v[b + 2] as usize;
            f.lfo_phase[k] = v[b + 3] * 0.01;
            f.lfo_fade[k] = v[b + 4] * 0.001 * sr;
            f.lfo_global[k] = v[b + 5] >= 0.5;
        }
        for s in 0..8 {
            let b = M1_SRC + s * MOD_STRIDE;
            f.slots[s] = (v[b] as usize, v[b + 1] as usize, v[b + 2] * 0.01);
        }
        f.vel_sens = v[VELOCITY] * 0.01;
        f.drift = v[DRIFT] * 0.01;
        f.spread = spread;
        f.glide_samples = v[GLIDE] * 0.001 * sr;

        let p = &mut self.fxp;
        p.tape_drive = v[TAPE_DRIVE] * 0.01;
        p.tape_mix = v[TAPE_MIX] * 0.01;
        p.tape_age = v[TAPE_AGE] * 0.01;
        p.tape_wow = v[TAPE_WOW] * 0.01;
        p.ensemble = v[CHORUS_MODE] >= 0.5;
        p.chorus_rate = v[CHORUS_RATE];
        p.chorus_depth = v[CHORUS_DEPTH] * 0.01;
        p.chorus_mix = v[CHORUS_MIX] * 0.01;
        let beats = DELAY_BEATS[(v[DELAY_TIME] as usize).min(DELAY_BEATS.len() - 1)];
        p.delay_s = (beats * 60.0 / bpm) as f32;
        p.delay_fb = v[DELAY_FEEDBACK] * 0.01;
        p.delay_mix = v[DELAY_MIX] * 0.01;
        p.ping_pong = v[DELAY_MODE] >= 0.5;
        p.rv_size = v[REVERB_SIZE] * 0.01;
        p.rv_decay_s = v[REVERB_DECAY] * 0.001;
        p.rv_tone = v[REVERB_TONE] * 0.01;
        p.rv_mix = v[REVERB_MIX] * 0.01;
        p.out_gain = db_to_gain(v[OUTPUT]);
        p.limiter = v[LIMITER] >= 0.5;
        let w = &mut self.swp;
        w.on = v[SW_ON] >= 0.5;
        w.kind = v[SW_TYPE] as usize;
        w.shape = v[SW_SHAPE] as usize;
        w.beats = sweep::RATE_BEATS[(v[SW_RATE] as usize).min(sweep::RATE_BEATS.len() - 1)];
        w.hz = v[SW_HZ];
        w.low_hz = v[SW_LOW];
        w.high_hz = v[SW_HIGH];
        w.reso = v[SW_RESO] * 0.01;
        w.drive = v[SW_DRIVE] * 0.01;
        w.mix = v[SW_MIX] * 0.01;
        w.trigger = v[SW_TRIGGER] as usize;
        w.phase = v[SW_PHASE] * 0.01;
        w.stereo_deg = sweep::STEREO_DEG[(v[SW_STEREO] as usize).min(sweep::STEREO_DEG.len() - 1)];
        w.smooth = v[SW_SMOOTH] * 0.01;
        self.tail_s = v[AMP_RELEASE] * 0.001 + Effects::tail_s(p) + Sweep::tail_s(w);
    }

    fn structure_of(v: &[f32]) -> [f32; STRUCTURE.len()] {
        let mut s = [0.0; STRUCTURE.len()];
        for (k, &i) in STRUCTURE.iter().enumerate() {
            s[k] = v[i];
        }
        s
    }

    /// Apply the new structure; voices reset the filters whose type changed.
    fn apply_structure(&mut self, s: [f32; STRUCTURE.len()]) {
        for k in 0..2 {
            if s[6 + k] != self.applied[6 + k] {
                for v in self.voices.iter_mut() {
                    v.reset_filter(k, s[6 + k] as usize);
                }
            }
        }
        self.applied = s;
    }

    fn kill_all(&mut self) {
        let n = STEAL_MS * 0.001 * self.sr;
        for v in self.voices.iter_mut() {
            if v.active {
                v.kill(n);
            }
        }
        self.mono = None;
    }

    /// A free physical voice, taking the most faded dying one if needed.
    fn free_slot(&mut self) -> usize {
        if let Some(i) = self.voices.iter().position(|v| !v.active) {
            return i;
        }
        let mut best = 0;
        let mut lvl = f32::MAX;
        for (i, v) in self.voices.iter().enumerate() {
            let l = if v.dying { v.level() } else { v.level() + 10.0 };
            if l < lvl {
                lvl = l;
                best = i;
            }
        }
        best
    }

    /// Make room for one more voice within the limit: fade out a released
    /// voice (the quietest) or else the oldest.
    fn make_room(&mut self) {
        let count = self.active_voices();
        if count < self.limit {
            return;
        }
        let mut victim = None;
        let mut score = f32::MAX;
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active || v.dying {
                continue;
            }
            // Released voices go first (by level), then the oldest held one.
            let s = if !v.gate {
                v.level()
            } else {
                10.0 + v.age as f32 * 1e-12
            };
            if s < score {
                score = s;
                victim = Some(i);
            }
        }
        if let Some(i) = victim {
            let n = STEAL_MS * 0.001 * self.sr;
            self.voices[i].kill(n);
        }
    }

    fn stack_push(&mut self, key: u8) {
        self.stack_remove(key);
        if self.stack_len == self.stack.len() {
            self.stack.copy_within(1.., 0);
            self.stack_len -= 1;
        }
        self.stack[self.stack_len] = key;
        self.stack_len += 1;
    }

    fn stack_remove(&mut self, key: u8) {
        if let Some(p) = self.stack[..self.stack_len].iter().position(|&k| k == key) {
            self.stack.copy_within(p + 1..self.stack_len, p);
            self.stack_len -= 1;
        }
    }

    fn held_any(&self) -> bool {
        self.held.iter().any(|h| *h)
    }

    fn note_on(&mut self, key: u8, vel: f32) {
        let key = key.min(127);
        let vel = vel.clamp(0.0, 1.0);
        let was_held = self.held_any();
        self.sweep.note_on(!was_held);
        self.held[key as usize] = true;
        self.counter += 1;
        let age = self.counter;
        if self.mode == MODE_POLY {
            if self.hold && !was_held {
                // Hold: a new chord replaces the one that is sustaining.
                for v in self.voices.iter_mut() {
                    if v.active && !v.dying && v.gate {
                        v.release();
                    }
                }
            }
            if let Some(v) = self
                .voices
                .iter_mut()
                .find(|v| v.active && !v.dying && v.key == key)
            {
                v.retrigger(&self.frame, key, vel, age, false, false);
                return;
            }
            self.make_room();
            let i = self.free_slot();
            let seed = self.next_seed();
            self.voices[i].start(&self.frame, key, vel, age, seed);
            return;
        }
        // Mono and legato: one voice, last note priority.
        let legato_mode = self.mode == MODE_LEGATO;
        let overlapped = self.stack_len > 0;
        self.stack_push(key);
        match self.mono {
            Some(i) if self.voices[i].active && !self.voices[i].dying => {
                let v = &mut self.voices[i];
                let sounding = v.gate;
                let legato = legato_mode && overlapped && sounding;
                let glide = !legato_mode || legato;
                v.retrigger(&self.frame, key, vel, age, glide, legato);
            }
            _ => {
                let i = self.free_slot();
                let seed = self.next_seed();
                self.voices[i].start(&self.frame, key, vel, age, seed);
                self.mono = Some(i);
            }
        }
    }

    fn note_off(&mut self, key: u8) {
        let key = key.min(127);
        self.held[key as usize] = false;
        if self.mode == MODE_POLY {
            if self.hold || self.pedal {
                return;
            }
            for v in self.voices.iter_mut() {
                if v.active && !v.dying && v.key == key && v.gate {
                    v.release();
                }
            }
            return;
        }
        let was_top = self.stack_len > 0 && self.stack[self.stack_len - 1] == key;
        self.stack_remove(key);
        let Some(i) = self.mono else { return };
        if !was_top || !self.voices[i].active {
            return;
        }
        if self.stack_len > 0 {
            let k = self.stack[self.stack_len - 1];
            self.voices[i].glide_to(&self.frame, k);
        } else if !self.hold && !self.pedal {
            self.voices[i].release();
        }
    }

    /// Release voices no key, pedal or hold keeps sounding.
    fn release_unheld(&mut self) {
        if self.hold || self.pedal {
            return;
        }
        for v in self.voices.iter_mut() {
            if v.active && !v.dying && v.gate && !self.held[v.key as usize] {
                v.release();
            }
        }
    }

    fn handle(&mut self, n: &Note) {
        match n.kind {
            NoteKind::Pressure(_) | NoteKind::PolyPressure { .. } | NoteKind::Program(_) => {}
            NoteKind::On { key, velocity } => self.note_on(key, velocity),
            NoteKind::Off { key, .. } => self.note_off(key),
            NoteKind::Choke { key } => {
                let len = STEAL_MS * 0.001 * self.sr;
                for v in self.voices.iter_mut() {
                    if v.active && v.key == key {
                        v.kill(len);
                    }
                }
                self.held[key.min(127) as usize] = false;
                self.stack_remove(key);
            }
            NoteKind::Bend(b) => self.bend = b.clamp(-1.0, 1.0),
            NoteKind::Cc(1, x) => self.wheel = x.clamp(0.0, 1.0),
            NoteKind::Cc(64, x) => {
                let down = x >= 0.5;
                if self.pedal && !down {
                    self.pedal = false;
                    self.release_unheld();
                }
                self.pedal = down;
            }
            NoteKind::Cc(..) => {}
            NoteKind::AllOff { .. } => {
                self.kill_all();
                self.held = [false; 128];
                self.stack_len = 0;
                self.pedal = false;
            }
        }
    }

    /// Play the arpeggiator's notes through the voices.
    fn play(&mut self, outs: &Outs, _pos: usize) {
        for o in outs.as_slice() {
            #[cfg(any(test, feature = "engine-tests"))]
            self.arp_log.push((self.clock + _pos as u64, *o));
            match *o {
                Out::On { key, vel } => self.note_on(key, vel),
                Out::Off { key } => self.note_off(key),
            }
        }
    }

    /// A note while the arpeggiator runs: keys and the pedal go to it,
    /// everything else to the voices.
    fn arp_input(&mut self, n: &Note, pos: usize) {
        let mut outs = Outs::default();
        match n.kind {
            NoteKind::On { key, velocity } => {
                self.arp
                    .key_on(key, velocity.clamp(0.0, 1.0), pos, &mut outs)
            }
            NoteKind::Off { key, .. } => self.arp.key_off(key, &mut outs),
            NoteKind::Choke { key } => {
                self.arp.key_off(key, &mut outs);
                self.play(&outs, pos);
                outs = Outs::default();
                self.handle(n);
            }
            NoteKind::Cc(64, x) => self.arp.set_pedal(x >= 0.5, &mut outs),
            NoteKind::AllOff { .. } => {
                self.arp.silence(&mut outs);
                self.play(&outs, pos);
                outs = Outs::default();
                self.arp.reset();
                self.handle(n);
            }
            _ => self.handle(n),
        }
        self.play(&outs, pos);
    }

    /// Start a block of the arpeggiator. A change of mode leaves no note
    /// on: turning it on takes over the keys that are down, turning it off
    /// ends its notes.
    fn arp_block(&mut self, st: arp::Settings, t: &Transport, block_offset: usize) {
        let mode = st.mode;
        let pattern = self.pattern;
        let mut outs = Outs::default();
        if mode == self.arp_mode {
            self.arp
                .begin_block(st, &pattern, t, block_offset, self.sr, &mut outs);
            self.play(&outs, 0);
            return;
        }
        self.arp.silence(&mut outs);
        self.play(&outs, 0);
        let from_off = self.arp_mode == arp::OFF;
        if from_off {
            self.arp.reset();
        }
        if mode != arp::OFF {
            let mut outs = Outs::default();
            self.arp
                .begin_block(st, &pattern, t, block_offset, self.sr, &mut outs);
            self.play(&outs, 0);
        }
        if from_off {
            for k in 0..128u8 {
                if self.held[k as usize] {
                    let mut o = Outs::default();
                    self.arp.key_on(k, 0.8, 0, &mut o);
                    self.play(&o, 0);
                }
            }
            if self.pedal {
                let mut o = Outs::default();
                self.arp.set_pedal(true, &mut o);
            }
        }
        if from_off || mode == arp::OFF {
            for v in self.voices.iter_mut() {
                if v.active && !v.dying && v.gate {
                    v.release();
                }
            }
            self.held = [false; 128];
            self.stack_len = 0;
            self.pedal = false;
        }
        if mode == arp::OFF {
            self.arp.reset();
        }
        self.arp_mode = mode;
    }

    /// Render a block; `notes` are sorted by offset within it.
    pub fn process(
        &mut self,
        v: &[f32],
        t: &Transport,
        block_offset: usize,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        // Structure: applied at once when nothing sounds, else at the
        // bottom of a short dip.
        let s = Self::structure_of(v);
        if !self.primed {
            self.applied = s;
            self.primed = true;
        }
        if s != self.applied {
            if self.voices.iter().all(|v| !v.active) {
                self.apply_structure(s);
            } else if self.dip_dir >= 0.0 {
                self.dip_dir = -1.0;
            }
        }
        // Voice mode, limit and hold.
        let mode = (v[VOICE_MODE] as usize).min(2);
        if mode != self.mode {
            self.kill_all();
            self.stack_len = 0;
            self.mode = mode;
        }
        self.limit = VOICE_NUMBERS[(v[VOICES] as usize).min(VOICE_NUMBERS.len() - 1)];
        while self.active_voices() > self.limit.max(1) {
            let oldest = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.active && !v.dying)
                .min_by_key(|(_, v)| v.age)
                .map(|(i, _)| i);
            match oldest {
                Some(i) => self.voices[i].kill(STEAL_MS * 0.001 * self.sr),
                None => break,
            }
        }
        // With the arpeggiator on, Hold latches the arpeggio instead.
        let arp_settings = arp::Settings::from_values(v);
        let arp_on = arp_settings.mode != arp::OFF || self.arp_mode != arp::OFF;
        let hold = v[HOLD] >= 0.5 && arp_settings.mode == arp::OFF;
        if self.hold && !hold {
            self.hold = false;
            if self.mode == MODE_POLY {
                self.release_unheld();
            } else if let Some(i) = self.mono {
                if self.stack_len == 0 && !self.pedal {
                    self.voices[i].release();
                }
            }
        }
        self.hold = hold;
        self.update(v, t);
        let bend_range = BEND_SEMIS[(v[BEND_RANGE] as usize).min(BEND_SEMIS.len() - 1)];
        if arp_on {
            self.arp_block(arp_settings, t, block_offset);
        }
        let arp_on = self.arp_mode != arp::OFF;

        let mut pos = 0;
        let mut ni = 0;
        while pos < n {
            while ni < notes.len() && (notes[ni].offset as usize) <= pos {
                let note = notes[ni];
                if arp_on {
                    self.arp_input(&note, pos);
                } else {
                    self.handle(&note);
                }
                ni += 1;
            }
            let mut next = if ni < notes.len() {
                (notes[ni].offset as usize).clamp(pos + 1, n)
            } else {
                n
            };
            if arp_on {
                let mut outs = Outs::default();
                self.arp.fire(pos, &mut outs);
                self.play(&outs, pos);
                next = next.min(self.arp.next_event(pos, n));
            }
            let end = (pos + CTRL).min(next).min(n);
            let len = end - pos;
            self.control(len, t, block_offset + pos, bend_range);
            let mut bl = [0.0f32; CTRL];
            let mut br = [0.0f32; CTRL];
            for voice in self.voices.iter_mut() {
                if voice.active {
                    voice.render(&self.frame, self.tables, len, &mut bl, &mut br);
                }
            }
            // The structural dip: down, switch at the end of the slice the
            // dip reached silence in (the voices rendered it with the old
            // structure), then up again.
            if self.dip_dir != 0.0 || self.dip < 1.0 {
                let mut bottom = false;
                for k in 0..len {
                    if !bottom {
                        self.dip = (self.dip + self.dip_dir * self.dip_step).clamp(0.0, 1.0);
                        if self.dip <= 0.0 && self.dip_dir < 0.0 {
                            bottom = true;
                        } else if self.dip >= 1.0 && self.dip_dir > 0.0 {
                            self.dip_dir = 0.0;
                        }
                    }
                    bl[k] *= self.dip;
                    br[k] *= self.dip;
                }
                if bottom {
                    let st = Self::structure_of(v);
                    self.apply_structure(st);
                    self.update(v, t);
                    self.dip_dir = 1.0;
                }
            }
            let (ol, or) = (&mut l[pos..end], &mut r[pos..end]);
            ol.copy_from_slice(&bl[..len]);
            or.copy_from_slice(&br[..len]);
            let bpm = t.bpm();
            let clock = sweep::Clock {
                bpm,
                song_beats: match t.beats {
                    Some(b) if t.playing => {
                        Some(b + (block_offset + pos) as f64 / self.sr as f64 * bpm / 60.0)
                    }
                    _ => None,
                },
            };
            self.sweep.process(&self.swp, clock, ol, or);
            self.fx.process(&self.fxp, ol, or);
            pos = end;
        }
        self.last_reduction = self.fx.take_reduction();
        // Anything not taken (offsets past the block) still counts.
        while ni < notes.len() {
            let note = notes[ni];
            if arp_on {
                self.arp_input(&note, n.saturating_sub(1));
            } else {
                self.handle(&note);
            }
            ni += 1;
        }
        if arp_on {
            self.arp.end_block(n);
        }
        self.clock += n as u64;
    }

    /// Per control tick: bend, wheel and the global LFOs.
    fn control(&mut self, len: usize, t: &Transport, at: usize, bend_range: f32) {
        let k = 1.0 - (-(len as f32) / (0.004 * self.sr)).exp();
        self.bend_s += (self.bend - self.bend_s) * k;
        self.wheel_s += (self.wheel - self.wheel_s) * k;
        self.frame.bend = self.bend_s * bend_range;
        self.frame.wheel = self.wheel_s;
        let any = self.voices.iter().any(|v| v.active);
        for i in 0..3 {
            if !self.frame.lfo_global[i] {
                continue;
            }
            let l = &mut self.glfo[i];
            if !any {
                l.age = 0.0;
            }
            let beats_per_cycle = SYNC_BEATS[self.frame.lfo_sync[i].min(SYNC_BEATS.len() - 1)];
            match t.beats {
                Some(b) if beats_per_cycle > 0.0 && t.playing => {
                    let now = b + at as f64 / self.sr as f64 * t.bpm() / 60.0;
                    let ph = now / beats_per_cycle + self.frame.lfo_phase[i] as f64;
                    l.lock(ph, len as f64);
                }
                _ => l.advance(
                    self.frame.lfo_hz[i] * len as f64 / self.sr as f64,
                    len as f64,
                ),
            }
            let fade = if self.frame.lfo_fade[i] > 0.0 {
                (l.age as f32 / self.frame.lfo_fade[i]).min(1.0)
            } else {
                1.0
            };
            self.frame.glfo[i] = l.value(self.frame.lfo_shape[i]) * fade;
        }
    }
}

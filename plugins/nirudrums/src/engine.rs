//! The audio engine: the look-ahead event queue, the drummer, voices that
//! play every mic channel of a hit (from RAM or streamed, resampled for
//! tuning and rate), chokes and the hi-hat pedal, the fifteen mixer
//! channels with their light processing, the synthetic room for kits
//! without room mics, the main mix and the meters.
//!
//! Nothing here allocates or locks: buffers are made in `new`, the kit
//! arrives through the mailbox (`try_lock`) and streamed audio through
//! the pool's atomics.
use crate::humanize::{Hit, Human, Settings};
use crate::kit::*;
use crate::loader::{Loaded, Mailbox};
use crate::mapping::{self, Play, Target};
use crate::params::*;
use crate::stream::{Streamer, CHUNK, SLOTS};
use niruaudio::dsp::{db_to_gain, Biquad, Shape};
use niruaudio::plugin::{AuxBus, Context, NoteKind};
use niruaudio::shared::Shared;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub const MAX_VOICES: usize = 64;
const SUB: usize = 256;
/// Window frames per channel for one sub-block (rates up to 3.9x).
const WIN: usize = SUB * 4 + 8;
const QUEUE: usize = 512;
const MAX_INST: usize = 1024;
/// The look-ahead latency, seconds.
pub const AHEAD: f32 = 0.025;

// Scope slots (the editor's view state and what the audio thread shows).
pub const SC_VIEW: usize = 0;
pub const SC_SEL: usize = 1;
pub const SC_SCROLL: usize = 2;
pub const SC_MSCROLL: usize = 3;
pub const SC_STATE: usize = 4;
pub const SC_PROGRESS: usize = 5;
pub const SC_GEN: usize = 6;
pub const SC_VOICES: usize = 7;
pub const SC_STREAMS: usize = 8;
pub const SC_UNDERRUNS: usize = 9;
pub const SC_HAT: usize = 10;
pub const SC_RAM: usize = 11;
pub const SC_RING_POS: usize = 12;
/// Peaks: main, then the fifteen channels.
pub const SC_METER: usize = 13;
/// A counter per piece, bumped on each hit.
pub const SC_HIT: usize = SC_METER + 1 + BUSES;
/// The last 32 hits: (piece, offset ms, velocity).
pub const SC_RING: usize = SC_HIT + PIECES;
pub const RING: usize = 32;
pub const SC_LASTKEY: usize = SC_RING + RING * 3;
pub const SC_KEYGEN: usize = SC_LASTKEY + 1;
pub const SC_BSCROLL: usize = SC_KEYGEN + 1;
pub const SCOPE_LEN: usize = SC_BSCROLL + 1;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ev {
    Hit {
        play: Play,
        vel: f32,
        hand: u8,
        ms: f32,
        seed: u64,
    },
    Choke(Target),
    ChokeKey(u8),
    Cc4(f32),
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    at: i64,
    ev: Ev,
}

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    ins: u16,
    sample: u32,
    piece: u8,
    art: u8,
    off_by: u32,
    pos: f64,
    inc: f64,
    /// Frames of the sample that can play (all, or the head when no
    /// stream slot was free).
    limit: usize,
    amp: f32,
    gl: [f32; MAX_CH],
    gr: [f32; MAX_CH],
    bus: [u8; MAX_CH],
    /// Room send gains per channel (synthetic room).
    send: [f32; MAX_CH],
    chans: usize,
    /// Frames since the start (decay envelope).
    t: u32,
    env: f32,
    fade: f32,
    fade_step: f32,
    age: u64,
    slot: i16,
    gen: u32,
    next_done: u32,
    lp: [f32; MAX_CH],
    lp_k: f32,
    lp_a: f32,
    /// Sub-blocks in a row below -110 dB (the tail is cut after a few).
    quiet: u8,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            active: false,
            ins: 0,
            sample: 0,
            piece: 0,
            art: 0,
            off_by: 0,
            pos: 0.0,
            inc: 1.0,
            limit: 0,
            amp: 0.0,
            gl: [0.0; MAX_CH],
            gr: [0.0; MAX_CH],
            bus: [0; MAX_CH],
            send: [0.0; MAX_CH],
            chans: 0,
            t: 0,
            env: 1.0,
            fade: 1.0,
            fade_step: 0.0,
            age: 0,
            slot: -1,
            gen: 0,
            next_done: 0,
            lp: [0.0; MAX_CH],
            lp_k: 0.0,
            lp_a: 1.0,
            quiet: 0,
        }
    }
}

/// A small feedback delay network: the room of kits without room mics.
struct Room {
    lines: [Vec<f32>; 4],
    pos: [usize; 4],
    damp: [f32; 4],
    pre_l: Vec<f32>,
    pre_r: Vec<f32>,
    pre_pos: usize,
    g: f32,
    damp_a: f32,
    energy: f32,
    /// Frames until the last input has reached the output (pre-delay and
    /// the longest line): the room must not be cleared before.
    hold: usize,
    hold_len: usize,
}

impl Room {
    fn new(sr: f32) -> Room {
        let ms = [31.3f32, 37.9, 43.1, 53.7];
        let lines = ms.map(|m| vec![0.0f32; (m * 0.001 * sr) as usize + 1]);
        let rt60 = 0.75f32;
        let mean = ms.iter().sum::<f32>() / 4.0 * 0.001;
        let g = 10f32.powf(-3.0 * mean / rt60);
        let pre = (0.007 * sr) as usize + 1;
        let hold_len = pre + lines.iter().map(|l| l.len()).max().unwrap_or(0);
        Room {
            lines,
            pos: [0; 4],
            damp: [0.0; 4],
            pre_l: vec![0.0; pre],
            pre_r: vec![0.0; pre],
            pre_pos: 0,
            g,
            damp_a: 1.0 - (-std::f32::consts::TAU * 5500.0 / sr).exp(),
            energy: 0.0,
            hold: 0,
            hold_len,
        }
    }

    fn clear(&mut self) {
        for l in self.lines.iter_mut() {
            l.fill(0.0);
        }
        self.pre_l.fill(0.0);
        self.pre_r.fill(0.0);
        self.damp = [0.0; 4];
        self.energy = 0.0;
        self.hold = 0;
    }

    /// Still sounding, or input on its way to the output.
    fn active(&self) -> bool {
        self.hold > 0 || self.energy > 1e-9
    }

    /// In place: the dry sends in, the room out.
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let mut e = 0.0f32;
        for i in 0..l.len() {
            if l[i] != 0.0 || r[i] != 0.0 {
                self.hold = self.hold_len;
            } else {
                self.hold = self.hold.saturating_sub(1);
            }
            let p = self.pre_pos;
            let (il, ir) = (self.pre_l[p], self.pre_r[p]);
            self.pre_l[p] = l[i];
            self.pre_r[p] = r[i];
            self.pre_pos = (p + 1) % self.pre_l.len();
            let mut o = [0.0f32; 4];
            for k in 0..4 {
                let line = &self.lines[k];
                o[k] = line[self.pos[k]];
            }
            // Householder feedback.
            let s = 0.5 * (o[0] + o[1] + o[2] + o[3]);
            let ins = [il, ir, il, ir];
            for k in 0..4 {
                let fb = (o[k] - s) * self.g;
                self.damp[k] += self.damp_a * (fb - self.damp[k]);
                let len = self.lines[k].len();
                self.lines[k][self.pos[k]] = self.damp[k] + 0.35 * ins[k];
                self.pos[k] = (self.pos[k] + 1) % len;
            }
            l[i] = 0.8 * (o[0] - o[2]) + 0.35 * o[1];
            r[i] = 0.8 * (o[1] - o[3]) + 0.35 * o[2];
            e += l[i].abs() + r[i].abs();
        }
        self.energy = e / l.len().max(1) as f32;
        // Clearing before the input came through would lose it (the bug
        // that kept the room silent: the pre-delay is longer than a block).
        if self.energy < 1e-9 && self.hold == 0 {
            self.clear();
        }
    }
}

/// A mixer channel's light processing.
#[derive(Clone, Copy, Default)]
struct Strip {
    hp: [Biquad; 2],
    hp_freq: f32,
    fast: f32,
    slow: f32,
    gl: f32,
    gr: f32,
    /// Frames the channel stays awake after its last input.
    awake: u32,
}

pub struct Engine {
    pub sr: f32,
    pub kit: Option<Box<Loaded>>,
    mail: Arc<Mailbox<Loaded>>,
    streamer: Arc<Streamer>,
    voices: Box<[Voice; MAX_VOICES]>,
    hist: Box<[History]>,
    queue: Vec<Pending>,
    clock: i64,
    human: Human,
    buses: Vec<[Vec<f32>; 2]>,
    room_in: [Vec<f32>; 2],
    room: Room,
    win: Vec<f32>,
    envb: Vec<f32>,
    ybuf: Vec<f32>,
    strips: [Strip; BUSES],
    main_gain: f32,
    /// The faders and the output have their levels (false until the first
    /// block: a hit there would glide in from silence).
    primed: bool,
    pub latency: u32,
    pub lookahead: bool,
    open: f32,
    age: u64,
    slot_used: [bool; SLOTS],
    slot_gen: [u32; SLOTS],
    rng: u32,
    ring_pos: usize,
    meters: [f32; BUSES + 1],
    swapping: bool,
    /// Hits played so far (tests).
    pub hits: u64,
    pub underruns: u32,
    /// The last hit: (instrument, region, velocity after humanizing).
    pub last: (usize, usize, f32),
}

fn rand_u(seed: &mut u32) -> f32 {
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *seed = x;
    (x >> 8) as f32 / 16_777_216.0
}

#[inline]
fn hermite(xm1: f32, x0: f32, x1: f32, x2: f32, t: f32) -> f32 {
    let c = (x1 - xm1) * 0.5;
    let v = x0 - x1;
    let w = c + v;
    let a = w + v + (x2 - x0) * 0.5;
    let b = w + a;
    ((a * t - b) * t + c) * t + x0
}

impl Engine {
    pub fn new(
        sr: f32,
        max_block: usize,
        mail: Arc<Mailbox<Loaded>>,
        streamer: Arc<Streamer>,
        lookahead: bool,
    ) -> Engine {
        let mb = max_block.max(1);
        Engine {
            sr,
            kit: Some(Box::new(Loaded::new(crate::builtin::kit_at(sr)))),
            mail,
            streamer,
            voices: Box::new([Voice::default(); MAX_VOICES]),
            hist: vec![History::default(); MAX_INST].into_boxed_slice(),
            queue: Vec::with_capacity(QUEUE),
            clock: 0,
            human: Human::default(),
            buses: (0..BUSES).map(|_| [vec![0.0; mb], vec![0.0; mb]]).collect(),
            room_in: [vec![0.0; mb], vec![0.0; mb]],
            room: Room::new(sr),
            win: vec![0.0; MAX_CH * WIN],
            envb: vec![0.0; SUB],
            ybuf: vec![0.0; SUB],
            strips: [Strip::default(); BUSES],
            main_gain: 1.0,
            primed: false,
            latency: if lookahead {
                (AHEAD * sr).round() as u32
            } else {
                0
            },
            lookahead,
            open: 0.0,
            age: 0,
            slot_used: [false; SLOTS],
            slot_gen: [0; SLOTS],
            rng: 0x1234_5678,
            ring_pos: 0,
            meters: [0.0; BUSES + 1],
            swapping: false,
            hits: 0,
            underruns: 0,
            last: (0, 0, 0.0),
        }
    }

    pub fn reset(&mut self) {
        self.stop_all();
        self.queue.clear();
        self.human.reset();
        self.room.clear();
        for h in self.hist.iter_mut() {
            *h = History::default();
        }
        for s in self.strips.iter_mut() {
            s.hp = [Biquad::default(); 2];
            s.fast = 0.0;
            s.slow = 0.0;
            s.awake = 0;
        }
        self.rng = 0x1234_5678;
    }

    fn stop_all(&mut self) {
        for k in 0..MAX_VOICES {
            if self.voices[k].active {
                self.end_voice(k);
            }
        }
    }

    fn end_voice(&mut self, k: usize) {
        let v = &mut self.voices[k];
        v.active = false;
        if v.slot >= 0 {
            let s = v.slot as usize;
            if let Some(l) = self.kit.as_ref() {
                if s < l.pool.len() {
                    l.pool.stop(s);
                }
            }
            if s < SLOTS {
                self.slot_used[s] = false;
            }
            v.slot = -1;
        }
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn has_tail(&self) -> bool {
        self.active_voices() > 0
            || !self.queue.is_empty()
            || self.room.energy > 1e-7
            || self.room.hold > 0
    }

    fn settings(values: &[f32], lookahead: bool) -> Settings {
        Settings {
            amount: values[HUMANIZE] / 100.0,
            timing: values[TIMING] / 100.0,
            velocity: values[VELOCITY] / 100.0,
            accent: values[ACCENT] / 100.0,
            drift: values[DRIFT] / 100.0,
            feel: values[FEEL].round() - 1.0,
            profile: values[DRUMMER].round() as usize,
            take: values[TAKE].round() as u32,
            ahead_ms: if lookahead { AHEAD * 1000.0 } else { 0.0 },
        }
    }

    fn push(&mut self, at: i64, ev: Ev) {
        if self.queue.len() >= QUEUE {
            return;
        }
        let i = self.queue.partition_point(|p| p.at <= at);
        self.queue.insert(i, Pending { at, ev });
    }

    /// One block: notes in, every channel out (`aux` may be shorter
    /// than fifteen buses).
    /// Rendering faster than real time (a bounce or a freeze): there is no
    /// deadline, so wait for the kit the project asks for and for every
    /// streamed chunk instead of playing the built-in kit or silence.
    /// Bounded, so a stuck disk cannot hang the host forever.
    fn wait_offline(&mut self, shared: &Shared) {
        use std::time::{Duration, Instant};
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(120) {
            let caught_up = self.mail.done_gen.load(Ordering::Acquire)
                == shared.strings_gen.load(Ordering::Acquire);
            if caught_up && !self.mail.pending() {
                break;
            }
            if self.mail.pending() && self.active_voices() == 0 {
                // Swapped below, at the start of this block.
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        if let Some(k) = self.kit.as_ref() {
            crate::stream::wait_filled(&k.pool, Duration::from_secs(10));
        }
    }

    pub fn process(
        &mut self,
        values: &[f32],
        ctx: &Context,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        let n = l.len();
        let shared = ctx.shared;
        if ctx.transport.offline {
            self.wait_offline(shared);
        }
        // A new kit: fade what plays, then swap.
        if self.mail.pending() {
            if self.active_voices() > 0 && !self.swapping {
                self.swapping = true;
                let step = 1.0 / (0.01 * self.sr);
                for v in self.voices.iter_mut().filter(|v| v.active) {
                    v.fade_step = v.fade_step.max(step);
                }
            } else if self.active_voices() == 0 {
                let took = if ctx.transport.offline {
                    self.mail.take_wait(&mut self.kit)
                } else {
                    self.mail.take(&mut self.kit)
                };
                if took {
                    self.slot_used = [false; SLOTS];
                    for h in self.hist.iter_mut() {
                        *h = History::default();
                    }
                }
                self.swapping = false;
            }
        }
        let set = Self::settings(values, self.lookahead);
        let lat = self.latency as i64;
        let map = values[MAPPING].round() as usize;
        let bpm = ctx.transport.bpm();
        let playing = ctx.transport.playing;
        // Incoming notes: humanize and queue them.
        for nt in ctx.notes {
            let at = self.clock + nt.offset as i64;
            match nt.kind {
                NoteKind::On { key, velocity } => {
                    shared.scope[SC_LASTKEY].set(key as f32);
                    let g = &shared.scope[SC_KEYGEN];
                    g.set((g.get() + 1.0) % 1e6);
                    let Some(kit) = self.kit.as_ref() else {
                        continue;
                    };
                    let Some(play) = mapping::resolve(map, key, &kit.data) else {
                        continue;
                    };
                    let (piece, art) = match play {
                        Play::Target(t) => match t {
                            Target::Art(a) | Target::Flam(a) => (art_piece(a), a),
                            Target::HatVar => (P_HIHAT, HAT_CLOSED),
                            Target::Choke(_) | Target::ChokeAll => {
                                self.push(at + lat, Ev::Choke(t));
                                continue;
                            }
                        },
                        Play::Instrument(i, _) => {
                            let ins = &kit.data.instruments[i];
                            (ins.piece, ins.art.unwrap_or(CLAP))
                        }
                    };
                    let beats = ctx
                        .transport
                        .beats
                        .filter(|_| playing)
                        .map(|b| b + nt.offset as f64 / self.sr as f64 * bpm / 60.0);
                    let p = self.human.play(
                        &Hit {
                            time: at as f64 / self.sr as f64,
                            beats,
                            piece,
                            art,
                            vel: velocity.clamp(0.0, 1.0),
                        },
                        &set,
                    );
                    let seed = match beats {
                        Some(b) => {
                            ((b * 960.0).round() as i64 as u64)
                                ^ ((key as u64) << 40)
                                ^ set.take as u64
                        }
                        None => {
                            self.age = self.age.wrapping_add(1);
                            self.age.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ key as u64
                        }
                    };
                    let shift = (p.ms * 0.001 * self.sr).round() as i64;
                    let when = at + lat + shift;
                    if let Play::Target(Target::Flam(a)) = play {
                        // A grace note 18 to 28 ms before, much softer.
                        let gap = ((0.018 + 0.01 * (seed % 97) as f32 / 97.0) * self.sr) as i64;
                        let grace = when - gap;
                        let (grace, main) = if grace < at {
                            (at, at + gap)
                        } else {
                            (grace, when)
                        };
                        self.push(
                            grace,
                            Ev::Hit {
                                play: Play::Target(Target::Art(a)),
                                vel: p.vel * 0.42,
                                hand: 1,
                                ms: p.ms,
                                seed: seed ^ 0xf1,
                            },
                        );
                        self.push(
                            main,
                            Ev::Hit {
                                play: Play::Target(Target::Art(a)),
                                vel: p.vel,
                                hand: 0,
                                ms: p.ms,
                                seed,
                            },
                        );
                    } else {
                        self.push(
                            when,
                            Ev::Hit {
                                play,
                                vel: p.vel,
                                hand: p.hand,
                                ms: p.ms,
                                seed,
                            },
                        );
                    }
                }
                NoteKind::Cc(4, v) => self.push(at + lat, Ev::Cc4(v)),
                NoteKind::Choke { key } => self.push(at + lat, Ev::ChokeKey(key)),
                NoteKind::AllOff { .. } => {
                    self.queue.clear();
                    let step = 1.0 / (0.005 * self.sr);
                    for v in self.voices.iter_mut().filter(|v| v.active) {
                        v.fade_step = v.fade_step.max(step);
                    }
                }
                _ => {}
            }
        }
        for b in self.buses.iter_mut() {
            b[0][..n].fill(0.0);
            b[1][..n].fill(0.0);
        }
        self.room_in[0][..n].fill(0.0);
        self.room_in[1][..n].fill(0.0);
        // Render between events.
        let end = self.clock + n as i64;
        let mut cur = 0usize;
        while let Some(p) = self.queue.first().copied() {
            if p.at >= end {
                break;
            }
            let at = ((p.at - self.clock).max(0) as usize).min(n);
            if at > cur {
                self.render(values, cur, at);
                cur = at;
            }
            self.queue.remove(0);
            self.event(p.ev, values, shared);
        }
        if cur < n {
            self.render(values, cur, n);
        }
        self.clock = end;
        self.mix(values, l, r, aux, n, shared);
        // What the editor shows.
        let sc = &shared.scope;
        sc[SC_VOICES].set(self.active_voices() as f32);
        sc[SC_HAT].set(self.open);
        if let Some(k) = self.kit.as_ref() {
            sc[SC_STREAMS].set(k.pool.active() as f32);
            let u = k.pool.underruns.load(Ordering::Relaxed) + self.underruns;
            sc[SC_UNDERRUNS].set(u as f32);
        }
    }

    fn event(&mut self, ev: Ev, values: &[f32], shared: &Shared) {
        match ev {
            Ev::Cc4(v) => {
                if values[HAT_CC] < 0.5 {
                    return;
                }
                let open = 1.0 - v.clamp(0.0, 1.0);
                // The pedal closes: a ringing open hat stops.
                if open < 0.15 && self.open >= 0.15 {
                    self.choke_where(|vc| hat_rings(vc.art) && vc.off_by == 0, 0.035);
                }
                self.open = open;
            }
            Ev::Choke(t) => match t {
                Target::Choke(p) => self.choke_where(|v| v.piece as usize == p as usize, 0.05),
                Target::ChokeAll => {
                    self.choke_where(|v| (P_RIDE..=P_SPLASH).contains(&(v.piece as usize)), 0.05)
                }
                _ => {}
            },
            Ev::ChokeKey(key) => {
                let map = values[MAPPING].round() as usize;
                let Some(k) = self.kit.as_ref() else { return };
                match mapping::resolve(map, key, &k.data) {
                    Some(Play::Target(Target::Art(a) | Target::Flam(a))) => {
                        let p = art_piece(a);
                        self.choke_where(|v| v.piece as usize == p, 0.05);
                    }
                    Some(Play::Instrument(i, _)) => self.choke_where(|v| v.ins as usize == i, 0.05),
                    _ => {}
                }
            }
            Ev::Hit {
                play,
                vel,
                hand,
                ms,
                seed,
            } => self.hit(play, vel, hand, ms, seed, values, shared),
        }
    }

    fn choke_where(&mut self, f: impl Fn(&Voice) -> bool, secs: f32) {
        let step = 1.0 / (secs.max(0.003) * self.sr);
        for v in self.voices.iter_mut().filter(|v| v.active) {
            if f(v) {
                v.fade_step = v.fade_step.max(step);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn hit(
        &mut self,
        play: Play,
        vel: f32,
        hand: u8,
        ms: f32,
        seed: u64,
        values: &[f32],
        shared: &Shared,
    ) {
        let Some(loaded) = self.kit.as_ref() else {
            return;
        };
        let kit = loaded.data.clone();
        let pool = loaded.pool.clone();
        let trims = loaded.trims.clone();
        let ins_i = match play {
            Play::Instrument(i, _) => Some(i),
            Play::Target(t) => {
                let a = match t {
                    Target::HatVar => {
                        if values[HAT_CC] >= 0.5 {
                            hat_for_openness(self.open)
                        } else {
                            HAT_CLOSED
                        }
                    }
                    Target::Art(a) | Target::Flam(a) => a,
                    _ => return,
                };
                kit.for_art(a)
            }
        };
        let Some(ii) = ins_i else { return };
        let Some(ins) = kit.instruments.get(ii) else {
            return;
        };
        let art = ins.art.unwrap_or(CLAP);
        let piece = ins.piece;
        // 2.0: the drum's own level, tune, pan and velocity curve.
        let t = ins.trim;
        let (t_db, t_tune, t_pan, t_curve) = (
            trims.get(t, 0),
            trims.get(t, 1),
            trims.get(t, 2),
            trims.get(t, 3),
        );
        let vel = curve_vel(vel, t_curve);
        // Chokes this hit causes.
        if ins.group != 0 {
            let g = ins.group;
            let selfc = kit.self_choke;
            let rel = ins
                .regions
                .first()
                .map(|r| r.release)
                .unwrap_or(0.0)
                .max(0.03);
            self.choke_where(|v| v.off_by == g && (selfc || v.ins as usize != ii), rel);
        } else if is_hat(art) && hat_closes(art) {
            self.choke_where(|v| hat_rings(v.art) && v.off_by == 0, 0.035);
        }
        for &(a, b) in &kit.chokes {
            if a as usize == ii {
                self.choke_where(|v| v.ins == b, 0.068);
            }
        }
        // Choose the hit.
        let var = values[VARIATION] / 100.0;
        let mut rs = (seed as u32 ^ (seed >> 32) as u32 ^ (hand as u32) << 7).max(1);
        let h = self.hist[ii % MAX_INST];
        let Some((ri, comp_db)) = choose_hand(ins, vel, var, &h, hand + 1, || rand_u(&mut rs))
        else {
            return;
        };
        self.hist[ii % MAX_INST].push(ri);
        self.last = (ii, ri, vel);
        let reg = ins.regions[ri];
        let Some(smp) = kit.samples.get(reg.sample as usize) else {
            return;
        };
        if smp.frames == 0 {
            return;
        }
        // Level: velocity, the kit's own dynamics, the piece.
        let dynp = values[DYNAMICS] / 60.0;
        let v = vel.clamp(0.02, 1.0);
        let db = match ins.select {
            Select::Ranged => reg.veltrack * dynp * 40.0 * v.log10(),
            Select::Level => {
                let base = comp_db;
                if dynp < 1.0 {
                    let have = ins.min_db + (ins.max_db - ins.min_db) * 1.0;
                    let lvl = smp.level_db + base;
                    base + (1.0 - dynp) * (have - lvl).max(0.0)
                } else {
                    base + (dynp - 1.0) * 20.0 * v.log10()
                }
            }
        };
        let few = ins.round_robins() < 3 || ins.select == Select::Level;
        let vscale = if few { 1.0 } else { 0.5 };
        let jit_db = var * 0.5 * (2.0 * rand_u(&mut rs) - 1.0);
        let plevel = values[piece_param(piece, P_LEVEL)];
        if plevel <= -36.0 + 1e-3 {
            return;
        }
        let amp = db_to_gain(db + jit_db + plevel + t_db) * reg.gain;
        let tune = values[piece_param(piece, P_TUNE)]
            + reg.tune
            + t_tune
            + vscale * var * 0.07 * (2.0 * rand_u(&mut rs) - 1.0);
        let inc = smp.rate as f64 / self.sr as f64 * 2f64.powf(tune as f64 / 12.0);
        let start = reg.offset as f64 + (vscale * var * rand_u(&mut rs) * 0.0008 * smp.rate) as f64;
        // Routing gains per mic channel.
        let oh = values[piece_param(piece, P_OH)] / 100.0;
        let room = values[piece_param(piece, P_ROOM)] / 100.0;
        let bleed = values[piece_param(piece, P_BLEED)] / 100.0;
        let synth_room =
            !kit.no_synth_room && !kit.channels.iter().any(|c| c.kind == ChanKind::Room);
        let rpan = (reg.pan + t_pan).clamp(-1.0, 1.0);
        let mut vc = Voice {
            active: true,
            ins: ii as u16,
            sample: reg.sample,
            piece: piece as u8,
            art,
            off_by: ins.off_by,
            pos: start,
            inc,
            limit: smp.frames,
            amp,
            chans: smp.chans.len().min(MAX_CH),
            ..Default::default()
        };
        for (c, sc) in smp.chans.iter().enumerate().take(MAX_CH) {
            let Some(ch) = kit.channels.get(sc.kit_ch as usize) else {
                continue;
            };
            let own = ch.home & (1 << piece) != 0;
            let k = match ch.kind {
                ChanKind::Direct => 1.0,
                ChanKind::Close => {
                    if own || ch.home == 0 {
                        1.0
                    } else {
                        bleed
                    }
                }
                ChanKind::Overhead => oh,
                ChanKind::Room => {
                    if t == NONE {
                        room
                    } else {
                        // A NIRU-DS mic layer at the drum's own level.
                        room * db_to_gain(trims.get(t, mic_field(ch.bus)))
                    }
                }
            };
            let (mut gl, mut gr) = (ch.gl, ch.gr);
            // A drum's own pan moves its close mic only (mic layers keep
            // their room image).
            let p = if ch.kind == ChanKind::Room && t_pan != 0.0 {
                reg.pan
            } else {
                rpan
            };
            if p != 0.0 {
                if (gl - gr).abs() < 1e-6 {
                    let (a, b) = pan_gains(p);
                    // NIRU-DS channels carry their mic level in the gain.
                    let g = if kit.no_synth_room {
                        gl / pan_gains(0.0).0.max(1e-9)
                    } else {
                        1.0
                    };
                    (gl, gr) = (a * g, b * g);
                } else if p > 0.0 {
                    gl *= 1.0 - p;
                } else {
                    gr *= 1.0 + p;
                }
            }
            vc.gl[c] = gl * k;
            vc.gr[c] = gr * k;
            vc.bus[c] = ch.bus as u8;
            if synth_room && (ch.kind == ChanKind::Direct || (ch.kind == ChanKind::Close && own)) {
                vc.send[c] = 0.5 * room;
            }
        }
        // A little tone variation when the kit has few round robins.
        if var > 0.0 {
            let k = vscale * var * 0.35 * rand_u(&mut rs);
            if k > 0.002 {
                vc.lp_k = k;
                let fc = 7000.0 + 7000.0 * rand_u(&mut rs);
                vc.lp_a = 1.0 - (-std::f32::consts::TAU * fc / self.sr).exp();
            }
        }
        // Stream the rest if it is longer than its head.
        if smp.streamed() {
            match (0..pool.len().min(SLOTS)).find(|&s| !self.slot_used[s]) {
                Some(s) => {
                    self.slot_used[s] = true;
                    self.slot_gen[s] = self.slot_gen[s].wrapping_add(1).max(1);
                    pool.start(s, self.slot_gen[s], reg.sample);
                    self.streamer.kick.store(true, Ordering::Release);
                    vc.slot = s as i16;
                    vc.gen = self.slot_gen[s];
                }
                None => vc.limit = smp.head_len,
            }
        }
        // A free voice, or the oldest. Too many of one instrument: the
        // oldest of them fades quickly.
        let same = self
            .voices
            .iter()
            .filter(|v| v.active && v.ins as usize == ii && v.fade_step == 0.0)
            .count();
        let limit = if matches!(piece, P_RIDE..=P_SPLASH) {
            6
        } else {
            4
        };
        if same >= limit {
            if let Some(old) = (0..MAX_VOICES)
                .filter(|&k| {
                    self.voices[k].active
                        && self.voices[k].ins as usize == ii
                        && self.voices[k].fade_step == 0.0
                })
                .min_by_key(|&k| self.voices[k].age)
            {
                self.voices[old].fade_step = 1.0 / (0.03 * self.sr);
            }
        }
        let slot = match (0..MAX_VOICES).find(|&k| !self.voices[k].active) {
            Some(k) => k,
            None => {
                let k = (0..MAX_VOICES)
                    .min_by(|&a, &b| {
                        let fa = self.voices[a].fade_step > 0.0;
                        let fb = self.voices[b].fade_step > 0.0;
                        fb.cmp(&fa)
                            .then(self.voices[a].age.cmp(&self.voices[b].age))
                    })
                    .unwrap_or(0);
                self.end_voice(k);
                k
            }
        };
        self.age += 1;
        vc.age = self.age;
        self.voices[slot] = vc;
        self.hits += 1;
        // The editor's lamps and the timing display.
        let sc = &shared.scope;
        let g = &sc[SC_HIT + piece];
        g.set((g.get() + 1.0) % 1e6);
        let rp = self.ring_pos % RING;
        sc[SC_RING + rp * 3].set(piece as f32);
        sc[SC_RING + rp * 3 + 1].set(ms);
        sc[SC_RING + rp * 3 + 2].set(vel);
        self.ring_pos = (self.ring_pos + 1) % RING;
        sc[SC_RING_POS].set(self.ring_pos as f32 + (self.hits % 1000) as f32 * 100.0);
    }

    /// Render every voice into the channel buffers, frames `a..b`.
    fn render(&mut self, values: &[f32], a: usize, b: usize) {
        let Some(loaded) = self.kit.as_ref() else {
            return;
        };
        let (kit, pool) = (loaded.data.clone(), loaded.pool.clone());
        let (kit, pool) = (&*kit, &*pool);
        let mut under = 0u32;
        for vi in 0..MAX_VOICES {
            if !self.voices[vi].active {
                continue;
            }
            let mut v = self.voices[vi];
            let Some(smp) = kit.samples.get(v.sample as usize) else {
                v.active = false;
                self.voices[vi] = v;
                continue;
            };
            // The piece's decay: hold 8 ms, then an exponential fade.
            let d = values[piece_param(v.piece as usize, P_DECAY)];
            let dmul = if d >= 99.9 {
                1.0
            } else {
                let tau = 0.02 * 2f32.powf(d / 100.0 * 7.0);
                (-1.0 / (tau * self.sr)).exp()
            };
            let hold = (0.008 * self.sr) as u32;
            let mut at = a;
            let mut done = false;
            while at < b && !done {
                let n = (b - at).min(SUB);
                // Frames left in the sample.
                let left = ((v.limit as f64 - 1.0 - v.pos) / v.inc).floor();
                let n = if left < n as f64 {
                    done = true;
                    left.max(0.0) as usize
                } else {
                    n
                };
                if n == 0 {
                    break;
                }
                // Envelope per frame.
                let end_fade = v.limit < smp.frames;
                for (j, e) in self.envb[..n].iter_mut().enumerate() {
                    if v.t > hold {
                        v.env *= dmul;
                    }
                    v.t = v.t.saturating_add(1);
                    if v.fade_step > 0.0 {
                        v.fade = (v.fade - v.fade_step).max(0.0);
                    }
                    let mut g = v.amp * v.env * v.fade;
                    if end_fade {
                        let rest = (v.limit as f64 - v.pos - j as f64 * v.inc) as f32;
                        g *= (rest / 1024.0).clamp(0.0, 1.0);
                    }
                    *e = g;
                }
                // The source window: frames i0..=i1 of every channel.
                let i0 = v.pos.floor() as i64 - 1;
                let i1 = (v.pos + (n - 1) as f64 * v.inc).floor() as i64 + 2;
                let wn = ((i1 - i0 + 1) as usize).min(WIN);
                let mut loud = 0.0f32;
                for c in 0..v.chans {
                    if v.gl[c] == 0.0 && v.gr[c] == 0.0 && v.send[c] == 0.0 {
                        continue;
                    }
                    let w = &mut self.win[c * WIN..c * WIN + wn];
                    let mut idx = i0;
                    let mut o = 0usize;
                    while o < wn {
                        let rem = wn - o;
                        if idx < 0 {
                            let k = ((-idx) as usize).min(rem);
                            w[o..o + k].fill(0.0);
                            o += k;
                            idx += k as i64;
                        } else if (idx as usize) < smp.head_len {
                            let s = idx as usize;
                            let k = (smp.head_len - s).min(rem);
                            w[o..o + k].copy_from_slice(&smp.head_ch(c)[s..s + k]);
                            o += k;
                            idx += k as i64;
                        } else if (idx as usize) < smp.frames && v.slot >= 0 {
                            let s = idx as usize - smp.head_len;
                            let seq = (s / CHUNK) as u32;
                            let off = s % CHUNK;
                            let k = (CHUNK - off).min(rem).min(smp.frames - idx as usize);
                            match pool.chunk(v.slot as usize, v.gen, seq) {
                                Some(ch) => {
                                    let base = c * CHUNK + off;
                                    w[o..o + k].copy_from_slice(&ch[base..base + k]);
                                }
                                None => {
                                    w[o..o + k].fill(0.0);
                                    under += 1;
                                }
                            }
                            o += k;
                            idx += k as i64;
                        } else {
                            w[o..].fill(0.0);
                            o = wn;
                        }
                    }
                    let (gl, gr, gs) = (v.gl[c], v.gr[c], v.send[c]);
                    let wp = w.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                    loud = loud.max(wp * gl.max(gr).max(gs));
                    let bus = v.bus[c] as usize;
                    let [bl, br] = &mut self.buses[bus];
                    let (bl, br) = (&mut bl[at..at + n], &mut br[at..at + n]);
                    let [sl, sr] = &mut self.room_in;
                    let (sl, sr) = (&mut sl[at..at + n], &mut sr[at..at + n]);
                    let exact = v.inc == 1.0 && v.pos.fract() == 0.0;
                    let base = v.pos - i0 as f64;
                    let ys = &mut self.ybuf[..n];
                    if exact {
                        let b0 = base as usize;
                        ys.copy_from_slice(&w[b0..b0 + n]);
                    } else {
                        for (j, y) in ys.iter_mut().enumerate() {
                            let p = base + j as f64 * v.inc;
                            let i = p as usize;
                            let t = (p - i as f64) as f32;
                            *y = hermite(w[i - 1], w[i], w[i + 1], w[i + 2], t);
                        }
                    }
                    let mut lp = v.lp[c];
                    if v.lp_k > 0.0 {
                        for y in ys.iter_mut() {
                            lp += v.lp_a * (*y - lp);
                            *y += v.lp_k * (lp - *y);
                        }
                    }
                    let env = &self.envb[..n];
                    for j in 0..n {
                        let y = ys[j] * env[j];
                        bl[j] += y * gl;
                        br[j] += y * gr;
                    }
                    if gs != 0.0 {
                        let (ql, qr) = (gs * gl, gs * gr);
                        for j in 0..n {
                            let y = ys[j] * env[j];
                            sl[j] += y * ql;
                            sr[j] += y * qr;
                        }
                    }
                    v.lp[c] = lp;
                    self.strips[bus].awake = (self.sr * 0.3) as u32;
                }
                v.pos += n as f64 * v.inc;
                at += n;
                // Done with chunks behind the read position.
                if v.slot >= 0 {
                    let need = v.pos.floor() as i64 - 2 - smp.head_len as i64;
                    while need >= 0 && (v.next_done as i64 + 1) * CHUNK as i64 <= need {
                        pool.done(v.slot as usize, v.gen, v.next_done);
                        v.next_done += 1;
                    }
                }
                // A long, inaudible tail: stop after four quiet sub-blocks.
                let g = self.envb[0].max(self.envb[n - 1]);
                if v.t as f32 > 0.2 * self.sr && loud * g < 3e-6 {
                    v.quiet += 1;
                } else {
                    v.quiet = 0;
                }
                if v.fade <= 0.0 || (v.env * v.amp < 1e-5) || v.quiet >= 4 {
                    done = true;
                }
            }
            self.voices[vi] = v;
            if done || v.pos >= v.limit as f64 - 1.0 {
                self.end_voice(vi);
            }
        }
        if under > 0 {
            if let Some(k) = self.kit.as_ref() {
                k.pool.underruns.fetch_add(under, Ordering::Relaxed);
            }
        }
    }

    /// Channel processing, aux outputs and the main mix.
    fn mix(
        &mut self,
        values: &[f32],
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
        n: usize,
        shared: &Shared,
    ) {
        // The synthetic room (kits without room mics).
        if self.room_in[0][..n].iter().any(|&x| x != 0.0)
            || self.room_in[1][..n].iter().any(|&x| x != 0.0)
            || self.room.active()
        {
            let [a, b] = &mut self.room_in;
            self.room.process(&mut a[..n], &mut b[..n]);
            let [bl, br] = &mut self.buses[B_ROOM];
            for i in 0..n {
                bl[i] += a[i];
                br[i] += b[i];
            }
            self.strips[B_ROOM].awake = self.strips[B_ROOM].awake.max(n as u32 + 1);
        }
        let solo = (0..BUSES).any(|b| values[bus_param(b, B_SOLO)] >= 0.5);
        let mirror = values[AUDIENCE] >= 0.5;
        let out_g = db_to_gain(values[OUTPUT]);
        let step = 1.0 / (0.01 * self.sr);
        let prime = !self.primed;
        if prime {
            self.primed = true;
            self.main_gain = out_g;
        }
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        for b in 0..BUSES {
            let st = &mut self.strips[b];
            let lvl = values[bus_param(b, B_LEVEL)];
            let mut g = if lvl <= -48.0 + 1e-3 {
                0.0
            } else {
                db_to_gain(lvl)
            };
            if values[bus_param(b, B_MUTE)] >= 0.5 || (solo && values[bus_param(b, B_SOLO)] < 0.5) {
                g = 0.0;
            }
            let mut pan = values[bus_param(b, B_PAN)] / 100.0;
            if mirror {
                pan = -pan;
            }
            let th = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
            let (tl, tr) = (
                g * th.cos() * std::f32::consts::SQRT_2,
                g * th.sin() * std::f32::consts::SQRT_2,
            );
            if prime {
                st.gl = tl;
                st.gr = tr;
            }
            if st.awake == 0 {
                st.gl = tl;
                st.gr = tr;
                continue;
            }
            st.awake = st.awake.saturating_sub(n as u32);
            let [bl, br] = &mut self.buses[b];
            let (bl, br) = (&mut bl[..n], &mut br[..n]);
            // High-pass.
            let hp = values[bus_param(b, B_HP)];
            if hp > 20.5 {
                if (hp - st.hp_freq).abs() > 0.01 {
                    for f in st.hp.iter_mut() {
                        f.design(Shape::HighPass, self.sr, hp, 0.707, 0.0);
                    }
                    st.hp_freq = hp;
                }
                for x in bl.iter_mut() {
                    *x = st.hp[0].tick(*x);
                }
                for x in br.iter_mut() {
                    *x = st.hp[1].tick(*x);
                }
            }
            // Punch: a transient shaper (fast against slow envelope).
            let punch = values[bus_param(b, B_PUNCH)] / 100.0;
            if punch.abs() > 0.005 {
                let af = 1.0 - (-1.0 / (0.0007 * self.sr)).exp();
                let a_s = 1.0 - (-1.0 / (0.02 * self.sr)).exp();
                let rel = 1.0 - (-1.0 / (0.06 * self.sr)).exp();
                for i in 0..n {
                    let x = bl[i].abs().max(br[i].abs());
                    st.fast += (if x > st.fast { af } else { rel }) * (x - st.fast);
                    st.slow += (if x > st.slow { a_s } else { rel }) * (x - st.slow);
                    let tr = ((st.fast - st.slow).max(0.0) / (st.slow + 1e-4)).min(4.0);
                    let gain = if punch > 0.0 {
                        1.0 + punch * 1.5 * tr
                    } else {
                        1.0 / (1.0 - punch * 1.5 * tr)
                    };
                    bl[i] *= gain;
                    br[i] *= gain;
                }
            }
            // Saturation: unity for small signals, rounder peaks.
            let sat = values[bus_param(b, B_SAT)] / 100.0;
            if sat > 0.001 {
                let d = 1.0 + 4.0 * sat;
                let inv = 1.0 / d;
                for x in bl.iter_mut().chain(br.iter_mut()) {
                    let y = (*x * d).tanh() * inv;
                    *x += sat.min(1.0) * (y - *x);
                }
            }
            // Audience view: the bus's own stereo image mirrored too.
            if mirror {
                bl.swap_with_slice(br);
            }
            // Fader and pan, smoothed.
            let main = values[bus_param(b, B_MAIN)] >= 0.5;
            let mut peak = 0.0f32;
            let out = aux.get_mut(b);
            match out {
                Some((al, ar)) => {
                    for i in 0..n {
                        st.gl += (tl - st.gl).clamp(-step, step);
                        st.gr += (tr - st.gr).clamp(-step, step);
                        let (x, y) = (bl[i] * st.gl, br[i] * st.gr);
                        al[i] = x;
                        ar[i] = y;
                        if main {
                            l[i] += x;
                            r[i] += y;
                        }
                        peak = peak.max(x.abs()).max(y.abs());
                    }
                }
                None => {
                    for i in 0..n {
                        st.gl += (tl - st.gl).clamp(-step, step);
                        st.gr += (tr - st.gr).clamp(-step, step);
                        let (x, y) = (bl[i] * st.gl, br[i] * st.gr);
                        if main {
                            l[i] += x;
                            r[i] += y;
                        }
                        peak = peak.max(x.abs()).max(y.abs());
                    }
                }
            }
            self.meters[b + 1] = self.meters[b + 1].max(peak);
        }
        let mut peak = 0.0f32;
        for i in 0..n {
            self.main_gain += (out_g - self.main_gain) * 0.002;
            l[i] *= self.main_gain;
            r[i] *= self.main_gain;
            peak = peak.max(l[i].abs()).max(r[i].abs());
        }
        self.meters[0] = self.meters[0].max(peak);
        // Meters fall 20 dB a second.
        let fall = 10f32.powf(-20.0 / 20.0 * n as f32 / self.sr);
        for (k, m) in self.meters.iter_mut().enumerate() {
            shared.scope[SC_METER + k].set(*m);
            *m *= fall;
            if *m < 1e-5 {
                *m = 0.0;
            }
        }
    }

    /// Active voices as (instrument, articulation, fading) (tests).
    pub fn voice_info(&self) -> Vec<(u16, u8, bool)> {
        self.voices
            .iter()
            .filter(|v| v.active)
            .map(|v| (v.ins, v.art, v.fade_step > 0.0))
            .collect()
    }

    /// The pool of the current kit (tests).
    pub fn pool(&self) -> Option<Arc<crate::stream::Pool>> {
        self.kit.as_ref().map(|k| k.pool.clone())
    }
}

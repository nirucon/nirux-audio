//! The engine: eight pads played from MIDI (or the editor and the app's
//! keys), each hit one big event with its own space, then the master
//! chain.
//!
//! A pad's hit is up to three real players (the model struck again with a
//! little other pitch and another seed, or the sample at a little other
//! speed). Each player is driven and filtered (velocity and the filter
//! sweep) and written to its own short delay line; the pad's space reads
//! the lines with one tap per player of the ensemble (a few milliseconds
//! apart, spread across the stereo field, drifting slowly), adds the far
//! echoes of its distance, darkens and lowers it with the distance and
//! pans it. The pad then goes to the main mix (or its own output) and to
//! the two sends.
//!
//! Everything is allocated in `new`; `process` never allocates or locks
//! (samples arrive through `try_lock` mailboxes, see `loader`).
use crate::loader::{Hand, PadSample, TRASH};
use crate::master::Master;
use crate::models::{self, decay_scale, Strike, BASE_HZ, MODEL_COUNT, RING_S};
use crate::params::*;
use niruaudio::dsp::{db_to_gain, Noise};
use niruaudio::engines::beat::inst::{k60, soft, Inst, Svf};
use niruaudio::plugin::{AuxBus, Note, NoteKind, Transport};
use niruaudio::shared::Shared;
use std::sync::Arc;

/// The most samples rendered at once (events cut slices shorter).
pub const CHUNK: usize = 64;
/// Every pad's gain into the mix (the kits sit near a master of 0 dB).
const PAD_GAIN: f32 = 1.6;
/// Hits a pad keeps sounding at once.
pub const POLY: usize = 4;
/// Real players per hit (the rest of an ensemble are taps on their lines).
pub const REAL: usize = 3;
/// Triggers waiting (a swell before its hit, a hit waiting for its
/// reversed sound).
const PEND: usize = 8;
/// The longest reversed synthesized hit (seconds).
pub const REV_SECONDS: f32 = 6.0;
/// Each pad's delay lines hold this much (seconds): the ensemble, the
/// pre-delay and the far echoes.
const LINE_SECONDS: f32 = 1.0;

/// Shared slots between the engine and the editor (`Shared::scope`).
pub mod scope {
    use crate::params::PADS;
    /// The editor's page.
    pub const PAGE: usize = 0;
    /// The pad the PAD page shows.
    pub const SELECTED: usize = 1;
    /// A pad learning its key (pad + 1; 0 none). The engine clears it.
    pub const LEARN: usize = 2;
    /// The source picker is open (1).
    pub const PICKER: usize = 3;
    /// The pad a file browser was opened for (pad + 1).
    pub const BROWSE_PAD: usize = 4;
    /// The layer the file browser fills.
    pub const BROWSE_LAYER: usize = 5;
    /// Each pad's light (its level, falling).
    pub const LIGHT: usize = 6;
    /// Held from the editor or the computer keys: velocity, 0 let go.
    pub const HELD: usize = LIGHT + PADS;
    /// A reversed synthesized pad is ready (1) or baking (0.5).
    pub const REV_READY: usize = HELD + PADS;
    /// Master meters: glue and limiter reduction (dB).
    pub const GLUE_GR: usize = REV_READY + PADS;
    pub const LIMIT_GR: usize = GLUE_GR + 1;
    /// Bumped when the loader has new pad information (names, waveforms).
    pub const INFO_GEN: usize = LIMIT_GR + 1;
    pub const END: usize = INFO_GEN + 1;
}

#[inline]
pub fn sget(shared: &Shared, slot: usize) -> f32 {
    shared.scope.get(slot).map_or(0.0, |s| s.get())
}

#[inline]
pub fn sset(shared: &Shared, slot: usize, v: f32) {
    if let Some(s) = shared.scope.get(slot) {
        s.set(v);
    }
}

/// What a hit plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Src {
    Model(usize),
    Sample,
    /// The pad's synthesized sound, baked and reversed.
    Reversed,
}

/// One hit of a pad: up to `REAL` players.
struct Hit {
    active: bool,
    src: Src,
    /// The sample played backwards (samples only).
    backwards: bool,
    n: usize,
    inst: [Inst; REAL],
    svf: [Svf; REAL],
    /// The per-hit low-pass: from `fc_a` to `fc_b` with progress `env`.
    filt: bool,
    fc_a: f32,
    fc_b: f32,
    env: f32,
    env_k: f32,
    ctl: u32,
    drive_g: f32,
    drive_n: f32,
    /// The bend applied so far (ratio).
    bent: f32,
}

impl Hit {
    fn new(sr: f32) -> Self {
        Hit {
            active: false,
            src: Src::Model(0),
            backwards: false,
            n: 1,
            inst: std::array::from_fn(|k| Inst::new(sr, 11 + k as u32)),
            svf: [Svf::default(); REAL],
            filt: false,
            fc_a: 18000.0,
            fc_b: 18000.0,
            env: 0.0,
            env_k: 0.0,
            ctl: 0,
            drive_g: 1.0,
            drive_n: 1.0,
            bent: 1.0,
        }
    }

    fn loudness(&self) -> f32 {
        self.inst[..self.n]
            .iter()
            .map(|i| if i.active { i.loudness() } else { 0.0 })
            .fold(0.0, f32::max)
    }
}

/// A rising swell before a hit.
struct Swell {
    on: bool,
    pos: u32,
    len: u32,
    gain: f32,
    svf: Svf,
    rng: Noise,
    ph: f32,
    f0: f32,
    top: f32,
}

#[derive(Clone, Copy, Default)]
struct Pending {
    on: bool,
    /// Samples until it fires.
    wait: u32,
    vel: f32,
    ghost: bool,
}

/// Bank B's ghost: 0.4 of the gain, an octave and a half darker and a
/// whole tone down.
pub const GHOST_GAIN: f32 = 0.4;
pub const GHOST_DARK: f32 = 0.354;
pub const GHOST_TUNE: f32 = 0.890_899_5;

/// The pad whose ghost key `key` is (bank B of a pad controller, 44 to 51,
/// pads 1 to 8), when no pad is mapped to it.
pub fn ghost_pad(key: u8) -> Option<usize> {
    niruaudio::hw::BANK_B
        .contains(&key)
        .then(|| (key - niruaudio::hw::BANK_B.start()) as usize)
}

/// Whether notes on MIDI channel `channel` (0 to 15) play ghosts: the
/// Ghost Channel (Off, 1 to 16).
fn ghost_on(v: &[f32], channel: u8) -> bool {
    let ch = v.get(GHOST_CH).map_or(0.0, |x| x.round());
    ch >= 1.0 && ch as u8 == channel + 1
}

/// A reversed synthesized sound being baked (a little each slice).
struct Bake {
    /// What it was baked for (0: nothing).
    key: u64,
    /// Baking now.
    busy: bool,
    ready: bool,
    pos: usize,
    len: usize,
    inst: Inst,
    /// A new key waits for the reversed hits playing the old one to fade.
    want: u64,
}

struct Pad {
    hits: Vec<Hit>,
    lines: [Vec<f32>; REAL],
    pbuf: [[f32; CHUNK]; REAL],
    swell: Swell,
    pending: [Pending; PEND],
    rev: Vec<f32>,
    bake: Bake,
    // The space.
    lp: [[f32; 2]; 2],
    pre: f32,
    dist: f32,
    level: f32,
    tap_ph: [f32; 12],
    /// Smoothed: pan, reverb send, delay send, the ensemble's spread
    /// (NaN until first used).
    sm: [f32; 4],
    /// Samples since anything went into the lines.
    quiet: usize,
    light: f32,
    rr: usize,
    rng: Noise,
    // Hold and repeat.
    midi_held: u8,
    ui_held: bool,
    /// Let go while the sustain pedal was down: held until it lifts.
    pedal_held: bool,
    rep_left: f64,
    /// Repeat Grid on Beat: the grid line (beats) the next repeat lands
    /// on (NaN: not placed yet).
    rep_next: f64,
    rep_vel: f32,
    /// The repeats play the bank B ghost (see `GHOST_*`).
    rep_ghost: bool,
}

impl Pad {
    /// Held by a key, the editor or the sustain pedal.
    fn held(&self) -> bool {
        self.midi_held > 0 || self.ui_held || self.pedal_held
    }
}

/// The values a pad renders with this block (the macros applied).
#[derive(Clone, Copy, Default)]
struct PadNow {
    src: usize,
    level: f32,
    rev_send: f32,
    dly_send: f32,
    tune: f32,
    decay: f32,
    tone: f32,
    reverse: bool,
    dist: f32,
    players: usize,
    swell_beats: f64,
    pan: f32,
    drive: f32,
    sweep: f32,
    choke: usize,
    sens: f32,
    vary: f32,
    layers: usize,
    own_out: bool,
    key: u8,
}

/// Tap offsets (ms) and positions (-1..1) of the ensemble's players.
const TAP_MS: [f32; 12] = [
    0.0, 11.0, 23.0, 7.0, 31.0, 17.0, 41.0, 3.0, 27.0, 37.0, 13.0, 47.0,
];
const TAP_POS: [f32; 12] = [
    0.0, -0.7, 0.7, -0.35, 0.35, -1.0, 1.0, -0.55, 0.55, -0.15, 0.15, -0.85,
];
/// Real players' pitch (cents) and level.
const PLAYER_CENTS: [f32; REAL] = [0.0, 9.0, -11.0];
const PLAYER_GAIN: [f32; REAL] = [1.0, 0.85, 0.8];
/// The far echoes of distance: times (s at full distance), levels, sides.
const ECHO_S: [f32; 3] = [0.17, 0.39, 0.71];
const ECHO_G: [f32; 3] = [1.0, 0.7, 0.45];
const ECHO_POS: [f32; 3] = [-0.6, 0.6, -0.2];

pub struct Engine {
    sr: f32,
    shared: Arc<Shared>,
    pads: Vec<Pad>,
    now: [PadNow; PADS],
    pub master: Master,
    line_len: usize,
    line_mask: usize,
    wpos: usize,
    // Live controls.
    mod_wheel: f32,
    /// The sustain pedal is down.
    pedal: bool,
    pressure: f32,
    push: f32,
    bend: f32,
    bend_target: f32,
    hit_count: u32,
    // The editor's held pads as last seen.
    ui_seen: [f32; PADS],
    learn_seen: f32,
    // Samples.
    samples: [Option<Arc<PadSample>>; PADS],
    keep: [Option<Arc<PadSample>>; TRASH],
    pub hand: Arc<Hand>,
    // Scratch.
    mix: [[f32; CHUNK]; 2],
    send_a: [[f32; CHUNK]; 2],
    send_b: [[f32; CHUNK]; 2],
    padout: [[f32; CHUNK]; 2],
    tmp: [f32; CHUNK],
    tail_s: f32,
    /// The tempo and the bar of the current block.
    bpm: f64,
    bar_beats: f64,
    /// Song position at the start of the current slice (host playing).
    beats: Option<f64>,
    /// The last block's song position and length (beats): tells a
    /// running position (the app's beat grid while stopped) from a
    /// stopped host's standing one.
    grid_prev: Option<(f64, f64)>,
    /// Repeat Grid on Beat with a running song position: the position at
    /// the current slice (beats), where the bar lines start, and the
    /// samples per beat.
    grid_at: Option<f64>,
    grid_origin: f64,
    grid_spb: f64,
}

impl Engine {
    pub fn new(sr: f32, shared: Arc<Shared>, hand: Arc<Hand>) -> Self {
        let line_len = ((sr * LINE_SECONDS) as usize + CHUNK + 8).next_power_of_two();
        let rev_len = (sr * REV_SECONDS) as usize;
        let pads = (0..PADS)
            .map(|p| Pad {
                hits: (0..POLY).map(|_| Hit::new(sr)).collect(),
                lines: std::array::from_fn(|_| vec![0.0; line_len]),
                pbuf: [[0.0; CHUNK]; REAL],
                swell: Swell {
                    on: false,
                    pos: 0,
                    len: 1,
                    gain: 0.0,
                    svf: Svf::default(),
                    rng: Noise::new(0x51e1 + p as u32),
                    ph: 0.0,
                    f0: 60.0,
                    top: 2000.0,
                },
                pending: [Pending::default(); PEND],
                rev: vec![0.0; rev_len],
                bake: Bake {
                    key: 0,
                    busy: false,
                    ready: false,
                    pos: 0,
                    len: 0,
                    inst: Inst::new(sr, 77 + p as u32),
                    want: 0,
                },
                lp: [[0.0; 2]; 2],
                pre: 0.0,
                dist: -1.0,
                level: 0.0,
                tap_ph: std::array::from_fn(|t| t as f32 * 0.37),
                sm: [f32::NAN; 4],
                quiet: usize::MAX / 2,
                light: 0.0,
                rr: 0,
                rng: Noise::new(0x9e37_79b9 ^ (p as u32 * 7919)),
                midi_held: 0,
                ui_held: false,
                pedal_held: false,
                rep_ghost: false,
                rep_left: 0.0,
                rep_next: f64::NAN,
                rep_vel: 0.0,
            })
            .collect();
        Engine {
            sr,
            shared,
            pads,
            now: [PadNow::default(); PADS],
            master: Master::new(sr),
            line_len,
            line_mask: line_len - 1,
            wpos: 0,
            mod_wheel: 0.0,
            pedal: false,
            pressure: 0.0,
            push: 0.0,
            bend: 0.0,
            bend_target: 0.0,
            hit_count: 0,
            ui_seen: [0.0; PADS],
            learn_seen: 0.0,
            samples: Default::default(),
            keep: Default::default(),
            hand,
            mix: [[0.0; CHUNK]; 2],
            send_a: [[0.0; CHUNK]; 2],
            send_b: [[0.0; CHUNK]; 2],
            padout: [[0.0; CHUNK]; 2],
            tmp: [0.0; CHUNK],
            tail_s: 4.0,
            bpm: 60.0,
            bar_beats: 4.0,
            beats: None,
            grid_prev: None,
            grid_at: None,
            grid_origin: 0.0,
            grid_spb: 0.0,
        }
    }

    pub fn reset(&mut self) {
        for p in self.pads.iter_mut() {
            for h in p.hits.iter_mut() {
                h.active = false;
            }
            for l in p.lines.iter_mut() {
                l.fill(0.0);
            }
            p.swell.on = false;
            p.pending = [Pending::default(); PEND];
            p.lp = [[0.0; 2]; 2];
            p.quiet = usize::MAX / 2;
            p.light = 0.0;
            p.rr = 0;
            p.midi_held = 0;
            p.ui_held = false;
            p.pedal_held = false;
            p.rep_left = 0.0;
        }
        self.master.reset();
        self.mod_wheel = 0.0;
        self.pedal = false;
        self.pressure = 0.0;
        self.push = 0.0;
        self.bend = 0.0;
        self.bend_target = 0.0;
        self.hit_count = 0;
    }

    /// Hits struck so far (tests).
    pub fn hit_count(&self) -> u32 {
        self.hit_count
    }

    /// How long the engine rings after the last hit (seconds).
    pub fn tail_s(&self) -> f32 {
        self.tail_s
    }

    /// Nothing sounds and nothing waits.
    pub fn idle(&self) -> bool {
        self.master.idle()
            && self.pads.iter().all(|p| {
                p.quiet > self.line_len
                    && !p.swell.on
                    && p.pending.iter().all(|x| !x.on)
                    && p.hits.iter().all(|h| !h.active)
            })
    }

    /// The values of every pad for this block.
    fn derive(&mut self, v: &[f32], push: f32) {
        let m_dist = (v[MACRO_DISTANCE] - 50.0) * 0.008;
        let m_decay = (v[MACRO_DECAY] - 50.0) * 0.8;
        let m_dark = (v[MACRO_DARKNESS] - 50.0) * 0.008;
        let map = v[NOTE_MAP] as usize;
        let mut longest = 0.0f32;
        for (p, now) in self.now.iter_mut().enumerate() {
            let g = |r: usize| v[pp(p, r)];
            let src = (g(P_SOURCE) as usize).min(SOURCE_COUNT - 1);
            let decay = decay_scale(g(P_DECAY) + m_decay);
            *now = PadNow {
                src,
                level: if g(P_LEVEL) <= -59.9 {
                    0.0
                } else {
                    db_to_gain(g(P_LEVEL))
                },
                rev_send: g(P_REVERB) * 0.01,
                dly_send: g(P_DELAY) * 0.01,
                tune: 2f32.powf(g(P_PITCH) / 12.0),
                decay,
                tone: (g(P_TONE) * 0.01 - m_dark).clamp(0.0, 1.0),
                reverse: g(P_REVERSE) >= 0.5,
                dist: (g(P_DISTANCE) * 0.01 + m_dist + push).clamp(0.0, 1.0),
                players: (g(P_ENSEMBLE) as usize + 1).clamp(1, 12),
                swell_beats: SWELL_BEATS[(g(P_SWELL) as usize).min(SWELLS.len() - 1)],
                pan: (g(P_PAN) * 0.01).clamp(-1.0, 1.0),
                drive: g(P_DRIVE) * 0.01,
                sweep: (g(P_SWEEP) * 0.01).clamp(-1.0, 1.0),
                choke: g(P_CHOKE) as usize,
                sens: g(P_VELSENS) * 0.01,
                vary: g(P_VARY) * 0.01,
                layers: g(P_LAYERS) as usize,
                own_out: g(P_OUTPUT) >= 0.5,
                key: pad_key(v, map, p),
            };
            if src >= SRC_FIRST_MODEL {
                let m = src - SRC_FIRST_MODEL;
                let ring = RING_S[m.min(MODEL_COUNT - 1)] * decay / now.tune.sqrt();
                longest = longest.max(ring);
            } else if src == SRC_SAMPLE {
                longest = longest.max(8.0);
            }
        }
        self.tail_s = (longest + LINE_SECONDS + Master::tail_s(v)).min(120.0);
    }

    /// The key of a reversed synthesized pad's bake (0: none wanted).
    fn bake_key(now: &PadNow) -> u64 {
        if !now.reverse || now.src < SRC_FIRST_MODEL {
            return 0;
        }
        let q = |x: f32| (x * 1000.0).round() as i64 as u64;
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for w in [now.src as u64, q(now.tune), q(now.decay), q(now.tone)] {
            h ^= w;
            h = h.wrapping_mul(0x1000_0000_01b3);
        }
        h | 1
    }

    /// Bake a little of every reversed pad (`budget` samples each).
    fn bake_step(&mut self, budget: usize) {
        let sr = self.sr;
        for (p, pad) in self.pads.iter_mut().enumerate() {
            let now = self.now[p];
            let key = Self::bake_key(&now);
            if key != pad.bake.key && key != pad.bake.want {
                pad.bake.want = key;
                // Reversed hits of the old sound fade first.
                for h in pad.hits.iter_mut() {
                    if h.active && h.src == Src::Reversed {
                        for i in h.inst.iter_mut() {
                            i.choke(15.0);
                        }
                    }
                }
            }
            if pad.bake.want != pad.bake.key {
                let playing = pad.hits.iter().any(|h| h.active && h.src == Src::Reversed);
                if !playing {
                    pad.bake.key = pad.bake.want;
                    pad.bake.ready = false;
                    pad.bake.busy = key != 0;
                    pad.bake.pos = 0;
                    if key != 0 {
                        let m = now.src - SRC_FIRST_MODEL;
                        let secs = (RING_S[m] * now.decay / now.tune.sqrt() + 0.2).min(REV_SECONDS);
                        pad.bake.len = ((secs * sr) as usize).min(pad.rev.len());
                        models::strike(
                            &mut pad.bake.inst,
                            m,
                            &Strike {
                                tune: now.tune,
                                decay: now.decay,
                                tone: now.tone,
                                hard: 0.8,
                                gain: 1.0,
                                seed: 0x5eed ^ p as u32,
                            },
                            sr,
                        );
                    }
                }
            }
            if pad.bake.busy {
                let end = (pad.bake.pos + budget).min(pad.bake.len);
                let seg = &mut pad.rev[pad.bake.pos..end];
                seg.fill(0.0);
                if pad.bake.inst.active {
                    pad.bake.inst.render(seg, &[]);
                }
                pad.bake.pos = end;
                if end >= pad.bake.len || !pad.bake.inst.active {
                    // Cut the silence at the end, then turn it around.
                    let mut len = end;
                    while len > 1 && pad.rev[len - 1].abs() < 1e-4 {
                        len -= 1;
                    }
                    let fade = ((0.004 * sr) as usize).min(len);
                    for k in 0..fade {
                        pad.rev[len - 1 - k] *= k as f32 / fade as f32;
                    }
                    pad.rev[..len].reverse();
                    pad.bake.len = len;
                    pad.bake.busy = false;
                    pad.bake.ready = true;
                }
            }
            let st = if key == 0 {
                0.0
            } else if pad.bake.ready && pad.bake.key == key {
                1.0
            } else {
                0.5
            };
            sset(&self.shared, scope::REV_READY + p, st);
        }
    }

    /// A hit on pad `p` now, or after its swell.
    fn press(&mut self, p: usize, vel: f32, swell: bool, ghost: bool) {
        let now = self.now[p];
        if now.src == SRC_EMPTY {
            return;
        }
        // The choke group: every hit of the group stops (this pad too).
        if now.choke > 0 {
            for q in 0..PADS {
                if self.now[q].choke == now.choke {
                    let pad = &mut self.pads[q];
                    for h in pad.hits.iter_mut() {
                        for i in h.inst.iter_mut() {
                            i.choke(25.0);
                        }
                    }
                    if q != p {
                        pad.swell.on = false;
                        for x in pad.pending.iter_mut() {
                            x.on = false;
                        }
                    }
                }
            }
        }
        if swell && now.swell_beats > 0.0 {
            let len = (now.swell_beats * 60.0 / self.bpm.max(1.0) * self.sr as f64) as u32;
            let len = len.max(32);
            let f0 = if now.src >= SRC_FIRST_MODEL {
                BASE_HZ[now.src - SRC_FIRST_MODEL] * now.tune
            } else {
                80.0 * now.tune
            };
            let pad = &mut self.pads[p];
            pad.swell.on = true;
            pad.swell.pos = 0;
            pad.swell.len = len;
            pad.swell.gain = 0.35 + 0.65 * vel;
            pad.swell.f0 = f0.clamp(30.0, 900.0);
            pad.swell.top = 900.0 + 3500.0 * now.tone;
            pad.swell.svf.clear();
            self.queue(p, len, vel, ghost);
            return;
        }
        if now.reverse && now.src >= SRC_FIRST_MODEL && !self.pads[p].bake.ready {
            self.queue(p, 0, vel, ghost);
            return;
        }
        self.strike(p, vel, ghost);
    }

    fn queue(&mut self, p: usize, wait: u32, vel: f32, ghost: bool) {
        let pad = &mut self.pads[p];
        let slot = pad.pending.iter().position(|x| !x.on).unwrap_or_else(|| {
            // Full: the one waiting longest makes room.
            (0..PEND).min_by_key(|&k| pad.pending[k].wait).unwrap_or(0)
        });
        pad.pending[slot] = Pending {
            on: true,
            wait,
            vel,
            ghost,
        };
    }

    /// Start a hit on pad `p` at once.
    fn strike(&mut self, p: usize, vel: f32, ghost: bool) {
        let now = self.now[p];
        let sr = self.sr;
        self.hit_count = self.hit_count.wrapping_add(1);
        let count = self.hit_count;
        let sample = self.samples[p].clone();
        let pad = &mut self.pads[p];
        let src = match now.src {
            SRC_EMPTY => return,
            SRC_SAMPLE => {
                if sample.as_ref().is_none_or(|s| s.spans.is_empty()) {
                    return;
                }
                Src::Sample
            }
            s if now.reverse => {
                if !pad.bake.ready || pad.bake.len < 2 {
                    return;
                }
                let _ = s;
                Src::Reversed
            }
            s => Src::Model(s - SRC_FIRST_MODEL),
        };
        // A free hit, else the quietest gives way.
        let slot = pad.hits.iter().position(|h| !h.active).unwrap_or_else(|| {
            (0..POLY)
                .min_by(|&a, &b| pad.hits[a].loudness().total_cmp(&pad.hits[b].loudness()))
                .unwrap_or(0)
        });
        let r = |rng: &mut Noise| rng.next();
        let vary = now.vary;
        let v_tune = 2f32.powf(r(&mut pad.rng) * vary * 0.3 / 12.0);
        let v_gain = 1.0 + r(&mut pad.rng) * vary * 0.18;
        let v_tone = r(&mut pad.rng) * vary * 0.08;
        let v_decay = 1.0 + r(&mut pad.rng) * vary * 0.15;
        let vel = vel.clamp(0.0, 1.0);
        let sens = now.sens;
        let mut gain = ((1.0 - sens) + sens * vel.powf(1.6)) * v_gain;
        let hard = (1.0 - sens) * 0.75 + sens * vel;
        // A soft hit sounds further away: darker.
        let mut fc0 = 18000.0 * 2f32.powf(-(1.0 - vel) * sens * 3.2 - (1.0 - now.tone) * 0.6);
        let n = now.players.min(REAL);
        let bend = 2f32.powf(self.bend / 12.0);
        // Bank B: the ghost of the pad (softer, darker, a whole tone down).
        let mut ghost_tune = 1.0;
        if ghost {
            gain *= GHOST_GAIN;
            fc0 *= GHOST_DARK;
            ghost_tune = GHOST_TUNE;
        }
        // Pick a layer (samples).
        let (lo, hi, rate_ratio) = match (&sample, src) {
            (Some(s), Src::Sample) => {
                let nl = s.spans.len();
                let k = match now.layers {
                    LAYERS_VEL => ((vel * nl as f32) as usize).min(nl - 1),
                    LAYERS_RANDOM => ((r(&mut pad.rng) * 0.5 + 0.5) * nl as f32) as usize % nl,
                    _ => {
                        pad.rr = (pad.rr + 1) % nl;
                        pad.rr
                    }
                };
                let (a, b) = s.spans[k];
                (a, b, s.rate as f64 / sr as f64)
            }
            _ => (0, 0, 1.0),
        };
        let h = &mut pad.hits[slot];
        h.active = true;
        h.src = src;
        h.backwards = now.reverse;
        h.n = n;
        h.bent = bend;
        for i in h.inst.iter_mut() {
            i.active = false;
        }
        for k in 0..n {
            let cents = if now.players > 1 {
                PLAYER_CENTS[k]
            } else {
                0.0
            };
            let tune = now.tune * v_tune * 2f32.powf(cents / 1200.0) * bend * ghost_tune;
            let g = gain * PLAYER_GAIN[k] / (n as f32).sqrt();
            let seed = count.wrapping_mul(0x9e37_79b9) ^ (p as u32 * 131 + k as u32 * 7);
            let i = &mut h.inst[k];
            match src {
                Src::Model(m) => {
                    models::strike(
                        i,
                        m,
                        &Strike {
                            tune,
                            decay: now.decay * v_decay,
                            tone: (now.tone + v_tone).clamp(0.0, 1.0),
                            hard,
                            gain: g,
                            seed,
                        },
                        sr,
                    );
                }
                Src::Sample | Src::Reversed => {
                    *i = Inst::new(sr, seed | 1);
                    i.active = true;
                    i.gain = g;
                    i.trim = 1.0;
                    i.smp = true;
                    i.pos = 0.0;
                    i.smp_lo = lo;
                    i.smp_hi = hi;
                    let base = if src == Src::Reversed {
                        // Baked at its pitch: only the bend and the spread.
                        (tune / now.tune) as f64
                    } else {
                        tune as f64 * rate_ratio
                    };
                    i.rate = base;
                    // Decay below noon shortens a sample (above: as it is).
                    let d = now.decay * v_decay;
                    i.smp_k = if d >= 0.999 {
                        1.0
                    } else {
                        k60(0.15 * 2f32.powf(d * 4.0), sr)
                    };
                    i.life_min = (0.02 * sr) as u32;
                }
            }
        }
        // The filter: velocity darkens; the sweep opens or closes it.
        let sw = now.sweep;
        let (a, b) = if sw < 0.0 {
            (fc0, fc0 * 2f32.powf(sw * 6.0))
        } else {
            (fc0 * 2f32.powf(-sw * 6.0), fc0)
        };
        h.fc_a = a.clamp(40.0, sr * 0.45);
        h.fc_b = b.clamp(40.0, sr * 0.45);
        h.filt = h.fc_a < 17000.0 || h.fc_b < 17000.0;
        h.env = 0.0;
        // The sweep takes about the hit's length.
        let t = 0.35 + 0.6 * now.decay.sqrt();
        h.env_k = 1.0 - (-(16.0) / (t * sr)).exp();
        h.ctl = 0;
        for s in h.svf.iter_mut() {
            s.clear();
            s.set(sr, h.fc_a, 0.75);
        }
        h.drive_g = 1.0 + now.drive * 9.0;
        h.drive_n = 1.0 / h.drive_g.powf(0.65);
        pad.light = pad.light.max(0.4 + 0.6 * vel);
        pad.quiet = 0;
    }

    /// Let go of pad `p` (a key or the editor): its repeat stops.
    fn release(&mut self, p: usize, ui: bool) {
        let pedal = self.pedal;
        let pad = &mut self.pads[p];
        if ui {
            pad.ui_held = false;
        } else {
            pad.midi_held = pad.midi_held.saturating_sub(1);
            // The sustain pedal holds it (its repeat goes on).
            if pedal {
                pad.pedal_held = true;
            }
        }
    }

    /// The repeat interval (samples), 0 off.
    fn repeat_samples(&self, v: &[f32]) -> f64 {
        let beats = match v[REPEAT] as usize {
            1 => 1.0,
            2 => 2.0,
            3 => self.bar_beats,
            4 => 2.0 * self.bar_beats,
            _ => return 0.0,
        };
        beats * 60.0 / self.bpm.max(1.0) * self.sr as f64
    }

    /// Repeat Grid on Beat with a running song position: the repeat
    /// interval in beats (None: off, or counted from the press).
    fn grid_interval(&self, v: &[f32]) -> Option<f64> {
        self.grid_at?;
        if v.get(REPEAT_GRID).map_or(GRID_KEY, |x| x.round() as usize) != GRID_BEAT {
            return None;
        }
        match v[REPEAT] as usize {
            1 => Some(1.0),
            2 => Some(2.0),
            3 => Some(self.bar_beats),
            4 => Some(2.0 * self.bar_beats),
            _ => None,
        }
    }

    /// The song position for the repeats' grid this block: the host's
    /// while it plays, or one that runs on by the block's length while
    /// stopped (the app's beat grid); None for a standing or missing one.
    fn grid_source(&mut self, t: &Transport, n: usize) -> Option<f64> {
        let Some(b) = t.beats.filter(|b| b.is_finite()) else {
            self.grid_prev = None;
            return None;
        };
        let len = n as f64 * self.bpm / 60.0 / self.sr as f64;
        let running = t.playing
            || self
                .grid_prev
                .is_some_and(|(pb, pl)| pl > 0.0 && (b - (pb + pl)).abs() < 0.25 * pl);
        self.grid_prev = Some((b, len));
        running.then_some(b)
    }

    /// Held pads on the grid: their next line placed again after a jump
    /// (a loop back, a skip ahead, a shorter interval), and the samples
    /// until it.
    fn grid_follow(&mut self, v: &[f32]) {
        let (Some(g), Some(int)) = (self.grid_at, self.grid_interval(v)) else {
            return;
        };
        let spb = self.grid_spb;
        let slack = 2.0 / spb.max(1e-9);
        for pad in self.pads.iter_mut().filter(|p| p.held()) {
            let n = pad.rep_next;
            // (A press may place its first line up to 1.05 intervals ahead.)
            if !n.is_finite() || n - g > 1.06 * int + slack || g - n > slack {
                pad.rep_next = line_after(self.grid_origin, int, g);
            }
            let left = (pad.rep_next - g) * spb;
            pad.rep_left = if left < 0.5 { 0.0 } else { left };
        }
    }

    /// Pad `p` pressed (a key or the editor) at velocity `vel`.
    fn down(&mut self, v: &[f32], p: usize, vel: f32, ui: bool, ghost: bool) {
        let rep = self.repeat_samples(v);
        let grid = self.grid_at.zip(self.grid_interval(v));
        let origin = self.grid_origin;
        let spb = self.grid_spb;
        let pad = &mut self.pads[p];
        let was_held = pad.held();
        if ui {
            pad.ui_held = true;
        } else {
            pad.midi_held = pad.midi_held.saturating_add(1);
        }
        if !was_held || rep <= 0.0 {
            pad.rep_left = rep;
            pad.rep_vel = vel;
            pad.rep_ghost = ghost;
            pad.rep_next = f64::NAN;
            // On the grid: the first repeat on the next line, skipping
            // one the press lands on or just before (it sounds already).
            if let Some((g, int)) = grid {
                let next = line_after(origin, int, g + 0.05 * int);
                pad.rep_next = next;
                pad.rep_left = (next - g) * spb;
            }
        }
        self.press(p, vel, true, ghost);
    }

    fn all_off(&mut self, hard: bool) {
        for pad in self.pads.iter_mut() {
            pad.midi_held = 0;
            pad.ui_held = false;
            pad.pedal_held = false;
            if hard {
                for h in pad.hits.iter_mut() {
                    h.active = false;
                }
                pad.swell.on = false;
                for x in pad.pending.iter_mut() {
                    x.on = false;
                }
                for l in pad.lines.iter_mut() {
                    l.fill(0.0);
                }
                pad.lp = [[0.0; 2]; 2];
                pad.quiet = usize::MAX / 2;
            }
        }
        if hard {
            self.master.kill_tails();
        }
    }

    /// Learn: pad `p` takes `key` (the map turns to Learned, keeping the
    /// others' keys).
    fn learn(&mut self, v: &[f32], p: usize, key: u8) {
        let map = v[NOTE_MAP] as usize;
        if map != MAP_LEARNED {
            for q in 0..PADS {
                self.shared
                    .set_from_audio(pp(q, P_NOTE), self.now[q].key as f32);
            }
            self.shared.set_from_audio(NOTE_MAP, MAP_LEARNED as f32);
        }
        self.shared.set_from_audio(pp(p, P_NOTE), key as f32);
        self.shared.mark_dirty_rt();
        for (q, now) in self.now.iter_mut().enumerate() {
            if q == p {
                now.key = key;
            }
        }
        sset(&self.shared, scope::LEARN, 0.0);
        self.learn_seen = 0.0;
    }

    fn note(&mut self, v: &[f32], n: &Note) {
        match n.kind {
            NoteKind::On { key, velocity } if velocity > 0.0 => {
                let learning = sget(&self.shared, scope::LEARN);
                if learning >= 1.0 {
                    let p = (learning as usize - 1).min(PADS - 1);
                    self.learn(v, p, key);
                }
                let mut mapped = false;
                for p in 0..PADS {
                    if self.now[p].key == key {
                        self.down(v, p, velocity, false, false);
                        mapped = true;
                    }
                }
                // Bank B of a pad controller (44 to 51, on the Ghost
                // Channel) where no pad sits: the eight pads' ghosts.
                if let Some(p) = ghost_pad(key).filter(|_| !mapped && ghost_on(v, n.channel)) {
                    self.down(v, p, velocity, false, true);
                }
            }
            NoteKind::On { key, .. } | NoteKind::Off { key, .. } => {
                let mut mapped = false;
                for p in 0..PADS {
                    if self.now[p].key == key {
                        self.release(p, false);
                        mapped = true;
                    }
                }
                if let Some(p) = ghost_pad(key).filter(|_| !mapped && ghost_on(v, n.channel)) {
                    self.release(p, false);
                }
            }
            NoteKind::Choke { key } => {
                for p in 0..PADS {
                    if self.now[p].key == key {
                        for h in self.pads[p].hits.iter_mut() {
                            for i in h.inst.iter_mut() {
                                i.choke(10.0);
                            }
                        }
                    }
                }
            }
            NoteKind::Bend(b) => self.bend_target = b * v[BEND],
            NoteKind::Cc(1, x) => self.mod_wheel = x,
            // The sustain pedal holds the pads let go (their repeats go
            // on) until it lifts.
            NoteKind::Cc(64, x) => {
                let on = x >= 0.5;
                if self.pedal && !on {
                    for pad in self.pads.iter_mut() {
                        pad.pedal_held = false;
                    }
                }
                self.pedal = on;
            }
            NoteKind::Pressure(x) => self.pressure = x,
            NoteKind::PolyPressure { value, .. } => self.pressure = value,
            NoteKind::AllOff { sound } => self.all_off(sound),
            _ => {}
        }
    }

    /// Render one block. `aux` holds the pads' own outputs the host gave.
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        v: &[f32],
        t: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        let _guard = niruaudio::dsp::DenormalGuard::new();
        let n = l.len().min(r.len());
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        for b in aux.iter_mut() {
            b.0.fill(0.0);
            b.1.fill(0.0);
        }
        // New samples from the loader; rendering faster than real time,
        // first wait (at most 30 s) until it has put in what the text
        // slots name, so a render right after opening a project has its
        // sample pads from the first block (1.6.3).
        if t.offline && self.hand.served.load(std::sync::atomic::Ordering::Acquire) {
            let (h, sh) = (&self.hand, &self.shared);
            niruaudio::settle::wait(|| {
                h.settled
                    .is(sh.strings_gen.load(std::sync::atomic::Ordering::Acquire))
                    || h.stop.load(std::sync::atomic::Ordering::Acquire)
            });
        }
        {
            let samples = &mut self.samples;
            let pads = &mut self.pads;
            self.hand.poll(&mut self.keep, |p, new| {
                // Hits reading the old sample stop.
                for h in pads[p].hits.iter_mut() {
                    if h.src == Src::Sample {
                        h.active = false;
                    }
                }
                std::mem::replace(&mut samples[p], new)
            });
        }
        self.bpm = if t.tempo > 1.0 {
            t.tempo
        } else {
            (v[TEMPO] as f64).clamp(20.0, 300.0)
        };
        self.bar_beats = t.bar_beats();
        let press_on = v[PRESSURE] >= 0.5;
        let push_target =
            (self.mod_wheel + if press_on { self.pressure } else { 0.0 }).min(1.0) * 0.6;
        self.derive(v, self.push);
        // The editor's pads and the computer keys.
        for p in 0..PADS {
            let h = sget(&self.shared, scope::HELD + p);
            let was = self.ui_seen[p];
            self.ui_seen[p] = h;
            if h > 0.0 && was <= 0.0 {
                self.down(v, p, h.min(1.0), true, false);
            } else if h <= 0.0 && was > 0.0 {
                self.release(p, true);
            }
        }
        let mut ni = 0;
        let mut at = 0;
        let beats0 = if t.playing { t.beats } else { None };
        let spb = self.bpm / 60.0 / self.sr as f64;
        // The repeats' grid (Repeat Grid on Beat).
        let grid0 = if v.get(REPEAT_GRID).map_or(GRID_KEY, |x| x.round() as usize) == GRID_BEAT {
            self.grid_source(t, n)
        } else {
            self.grid_prev = None;
            None
        };
        self.grid_origin = t.bar_start.filter(|b| b.is_finite()).unwrap_or(0.0);
        self.grid_spb = 1.0 / spb.max(1e-12);
        while at < n {
            self.grid_at = grid0.map(|b| b + at as f64 * spb);
            // Events at this point.
            while ni < notes.len() && (notes[ni].offset as usize) <= at {
                let note = notes[ni];
                self.note(v, &note);
                ni += 1;
            }
            // Due repeats and waiting hits.
            self.grid_follow(v);
            self.fire_due(v);
            // The slice ends at the next event, repeat or waiting hit.
            let mut end = (at + CHUNK).min(n);
            if ni < notes.len() {
                end = end.min((notes[ni].offset as usize).max(at + 1));
            }
            for pad in self.pads.iter() {
                if pad.held() && pad.rep_left > 0.0 {
                    let due = at + (pad.rep_left.ceil() as usize).max(1);
                    end = end.min(due);
                }
                for x in pad.pending.iter() {
                    if x.on && x.wait > 0 {
                        end = end.min(at + x.wait as usize);
                    }
                }
            }
            let m = end - at;
            // Live controls glide.
            let kc = 1.0 - (-(m as f32) / (0.05 * self.sr)).exp();
            self.push += (push_target - self.push) * kc;
            let bend_old = self.bend;
            self.bend += (self.bend_target - self.bend) * (kc * 4.0).min(1.0);
            if (self.bend - bend_old).abs() > 1e-6 {
                self.apply_bend();
            }
            // Reversed sounds bake a little (four times real time).
            self.bake_step(m * 4);
            self.beats = beats0.map(|b| b + at as f64 * spb);
            self.render(v, at, m, l, r, aux);
            // Time passes for the repeats and the waiting hits.
            for pad in self.pads.iter_mut() {
                if pad.held() {
                    pad.rep_left -= m as f64;
                }
                for x in pad.pending.iter_mut() {
                    if x.on {
                        x.wait = x.wait.saturating_sub(m as u32);
                    }
                }
            }
            at = end;
        }
        self.grid_at = grid0.map(|b| b + n as f64 * spb);
        while ni < notes.len() {
            let note = notes[ni];
            self.note(v, &note);
            ni += 1;
        }
        // Lights and meters.
        let fall = (-(n as f32) / (0.25 * self.sr)).exp();
        for (p, pad) in self.pads.iter_mut().enumerate() {
            sset(&self.shared, scope::LIGHT + p, pad.light);
            pad.light *= fall;
            if pad.light < 1e-3 {
                pad.light = 0.0;
            }
        }
        sset(&self.shared, scope::GLUE_GR, self.master.glue_gr());
        sset(&self.shared, scope::LIMIT_GR, self.master.limit_gr());
        // A learn the editor cancelled.
        self.learn_seen = sget(&self.shared, scope::LEARN);
    }

    /// Repeats that are due and waiting hits whose time came.
    fn fire_due(&mut self, v: &[f32]) {
        let rep = self.repeat_samples(v);
        for p in 0..PADS {
            let held = self.pads[p].held();
            if held && rep > 0.0 && self.pads[p].rep_left <= 0.0 {
                if self.pads[p].rep_left == 0.0 && rep <= 0.0 {
                    continue;
                }
                let vel = self.pads[p].rep_vel;
                let ghost = self.pads[p].rep_ghost;
                if let (Some(g), Some(int)) = (self.grid_at, self.grid_interval(v)) {
                    // The next line of the grid (this one is due now).
                    let next = line_after(self.grid_origin, int, g + 0.25 * int);
                    self.pads[p].rep_next = next;
                    self.pads[p].rep_left = (next - g) * self.grid_spb;
                } else {
                    self.pads[p].rep_left += rep;
                    if self.pads[p].rep_left <= 0.0 {
                        self.pads[p].rep_left = rep;
                    }
                }
                // Repeats play without their swell.
                self.press(p, vel, false, ghost);
            }
            for k in 0..PEND {
                let x = self.pads[p].pending[k];
                if !x.on || x.wait > 0 {
                    continue;
                }
                let now = self.now[p];
                if now.reverse && now.src >= SRC_FIRST_MODEL && !self.pads[p].bake.ready {
                    continue;
                }
                self.pads[p].pending[k].on = false;
                self.strike(p, x.vel, x.ghost);
            }
        }
    }

    /// The bend moved: every sounding hit follows.
    fn apply_bend(&mut self) {
        let ratio = 2f32.powf(self.bend / 12.0);
        for pad in self.pads.iter_mut() {
            for h in pad.hits.iter_mut() {
                if h.active && (h.bent - ratio).abs() > 1e-6 {
                    let rel = ratio / h.bent;
                    for i in h.inst[..h.n].iter_mut() {
                        i.retune(rel);
                    }
                    h.bent = ratio;
                }
            }
        }
    }

    /// Render `m` samples from `at` into the outputs.
    fn render(
        &mut self,
        v: &[f32],
        at: usize,
        m: usize,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        let sr = self.sr;
        for c in 0..2 {
            self.mix[c][..m].fill(0.0);
            self.send_a[c][..m].fill(0.0);
            self.send_b[c][..m].fill(0.0);
        }
        let mask = self.line_mask;
        let w0 = self.wpos;
        for p in 0..PADS {
            let now = self.now[p];
            let sample = self.samples[p].clone();
            let pad = &mut self.pads[p];
            let busy = pad.hits.iter().any(|h| h.active) || pad.swell.on;
            if !busy && pad.quiet > self.line_len + CHUNK {
                // Silent: the lines are already clear.
                continue;
            }
            for b in pad.pbuf.iter_mut() {
                b[..m].fill(0.0);
            }
            // ------------------------------------------ the players
            for h in pad.hits.iter_mut() {
                if !h.active {
                    continue;
                }
                let mut any = false;
                for k in 0..h.n {
                    if !h.inst[k].active {
                        continue;
                    }
                    any = true;
                    let tmp = &mut self.tmp[..m];
                    tmp.fill(0.0);
                    match h.src {
                        Src::Model(_) => h.inst[k].render(tmp, &[]),
                        Src::Sample => {
                            if let Some(s) = sample.as_ref() {
                                let data = if h.backwards { &s.rev } else { &s.fwd };
                                h.inst[k].render(tmp, data);
                            } else {
                                h.inst[k].active = false;
                            }
                        }
                        Src::Reversed => {
                            let len = pad.bake.len.min(pad.rev.len());
                            h.inst[k].render(tmp, &pad.rev[..len]);
                        }
                    }
                    // Drive, then the hit's filter.
                    let dg = h.drive_g;
                    let dn = h.drive_n;
                    let drive = dg > 1.001;
                    let out = &mut pad.pbuf[k];
                    let mut ctl = h.ctl;
                    let mut env = h.env;
                    for (j, x) in tmp.iter().enumerate() {
                        let mut y = *x;
                        if drive {
                            y = soft(y * dg) * dn * 1.25;
                        }
                        if h.filt {
                            if ctl % 16 == 0 {
                                let fc = h.fc_a * (h.fc_b / h.fc_a).powf(env);
                                h.svf[k].set(sr, fc, 0.75);
                                env += (1.0 - env) * h.env_k;
                            }
                            ctl = ctl.wrapping_add(1);
                            y = h.svf[k].tick(y).0;
                        }
                        out[j] += y;
                    }
                    if k == h.n - 1 || h.n == 1 {
                        h.ctl = ctl;
                        h.env = env;
                    }
                }
                if !any {
                    h.active = false;
                }
            }
            // ------------------------------------------ the swell
            if pad.swell.on {
                let s = &mut pad.swell;
                let out = &mut pad.pbuf[0];
                for o in out[..m].iter_mut() {
                    if s.pos >= s.len {
                        s.on = false;
                        break;
                    }
                    let t = s.pos as f32 / s.len as f32;
                    if s.pos % 16 == 0 {
                        let fc = 120.0 * (s.top / 120.0).powf(t);
                        s.svf.set(sr, fc, 1.4);
                    }
                    let mut e = t * t * t;
                    let left = s.len - s.pos;
                    let edge = (0.003 * sr) as u32;
                    if left < edge {
                        e *= left as f32 / edge as f32;
                    }
                    let x = s.svf.tick(s.rng.next()).1 * 1.6;
                    let f = s.f0 * (0.5 + 0.5 * t);
                    s.ph += f / sr;
                    if s.ph >= 1.0 {
                        s.ph -= 1.0;
                    }
                    let tone = (std::f32::consts::TAU * s.ph).sin();
                    *o += s.gain * e * (x * 0.8 + tone * 0.3);
                    s.pos += 1;
                }
            }
            // ------------------------------------------ into the lines
            let mut loud = 0.0f32;
            for k in 0..REAL {
                let line = &mut pad.lines[k];
                for j in 0..m {
                    let x = pad.pbuf[k][j];
                    loud = loud.max(x.abs());
                    line[(w0 + j) & mask] = x;
                }
            }
            if loud > 1e-6 {
                pad.quiet = 0;
            } else {
                pad.quiet = pad.quiet.saturating_add(m);
            }
            // ------------------------------------------ the space
            let dist_t = now.dist;
            if pad.dist < 0.0 {
                pad.dist = dist_t;
                pad.pre = 0.06 * dist_t * dist_t * sr;
                pad.level = now.level * PAD_GAIN * (1.0 - 0.5 * dist_t);
            }
            let kd = 1.0 - (-(m as f32) / (0.08 * sr)).exp();
            let d0 = pad.dist;
            pad.dist += (dist_t - pad.dist) * kd;
            let d1 = pad.dist;
            let pre0 = pad.pre;
            let pre_t = 0.06 * d1 * d1 * sr;
            pad.pre += (pre_t - pad.pre) * (1.0 - (-(m as f32) / (0.25 * sr)).exp());
            let pre1 = pad.pre;
            let lv0 = pad.level;
            pad.level += (now.level * PAD_GAIN * (1.0 - 0.5 * d1) - pad.level) * kd;
            let lv1 = pad.level;
            // Smoothed per slice and moved sample by sample: the pan, the
            // sends, the ensemble's spread (the Size macro), so turning
            // them never clicks.
            let ks = 1.0 - (-(m as f32) / (0.03 * sr)).exp();
            let players = now.players;
            let nreal = players.min(REAL);
            let size = (v[MACRO_SIZE] * 0.01).clamp(0.0, 1.0);
            let spread_t = (0.5 + 0.5 * players as f32 / 12.0) * (0.6 + 0.8 * size);
            if pad.sm[0].is_nan() {
                pad.sm = [now.pan, now.rev_send, now.dly_send, spread_t];
            }
            let sm0 = pad.sm;
            for (x, t) in pad
                .sm
                .iter_mut()
                .zip([now.pan, now.rev_send, now.dly_send, spread_t])
            {
                *x += (t - *x) * ks;
            }
            let sm1 = pad.sm;
            let (pan0, pan1) = (sm0[0], sm1[0]);
            let width = if players > 1 {
                ((players - 1) as f32 / 4.0).min(1.0) * 0.8
            } else {
                0.0
            };
            let tgain = 1.0 / (players as f32).powf(0.35);
            let gains = |pos: f32| {
                let a = (pos.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
                (a.cos(), a.sin())
            };
            // (line, offset at the start, at the end, gains l r at the
            // start, at the end).
            let mut taps: [(usize, f32, f32, [f32; 4]); 12] = [(0, 0.0, 0.0, [0.0; 4]); 12];
            for (ti, tap) in taps.iter_mut().enumerate().take(players) {
                let depth = if ti > 0 { 0.00025 * sr } else { 0.0 };
                let ph0 = pad.tap_ph[ti];
                let rate = (0.13 + 0.07 * ti as f32) * m as f32 / sr;
                pad.tap_ph[ti] = (ph0 + rate).fract();
                let lfo0 = (std::f32::consts::TAU * ph0).sin() * depth;
                let lfo1 = (std::f32::consts::TAU * pad.tap_ph[ti]).sin() * depth;
                let off0 = TAP_MS[ti] * sm0[3] * 0.001 * sr;
                let off1 = TAP_MS[ti] * sm1[3] * 0.001 * sr;
                let (l0, r0) = gains(pan0 + TAP_POS[ti] * width);
                let (l1, r1) = gains(pan1 + TAP_POS[ti] * width);
                *tap = (
                    ti % nreal,
                    off0 + lfo0,
                    off1 + lfo1,
                    [l0 * tgain, r0 * tgain, l1 * tgain, r1 * tgain],
                );
            }
            // Far echoes of the distance (times and levels move with it).
            let eg0 = 0.42 * d0.powf(1.5);
            let eg1 = 0.42 * d1.powf(1.5);
            let mut echoes = [(0.0f32, 0.0f32, [0.0f32; 4]); 3];
            for (e, x) in echoes.iter_mut().enumerate() {
                let t0 = ECHO_S[e] * (0.45 + 0.55 * d0) * sr;
                let t1 = ECHO_S[e] * (0.45 + 0.55 * d1) * sr;
                let (l0, r0) = gains(pan0 * 0.5 + ECHO_POS[e]);
                let (l1, r1) = gains(pan1 * 0.5 + ECHO_POS[e]);
                let (g0, g1) = (eg0 * ECHO_G[e], eg1 * ECHO_G[e]);
                *x = (t0, t1, [l0 * g0, r0 * g0, l1 * g1, r1 * g1]);
            }
            let echo_on = eg0.max(eg1) > 1e-5;
            // The distance's darkening: two one-poles, open near and under
            // 1 kHz across the valley.
            let fc = (20000.0 * 2f32.powf(-d1 * 4.4)).min(sr * 0.45);
            let c = 1.0 - (-std::f32::consts::TAU * fc / sr).exp();
            let inv = 1.0 / m as f32;
            let lines = &pad.lines;
            let read = |k: usize, at: f32| -> f32 {
                let i = at.floor();
                let f = at - i;
                let i = i as isize;
                let line = &lines[k];
                let g = |o: isize| line[((w0 as isize + o) as usize) & mask];
                let (a, b, cc, d) = (g(i - 1), g(i), g(i + 1), g(i + 2));
                let c1 = 0.5 * (cc - a);
                let c2 = a - 2.5 * b + 2.0 * cc - 0.5 * d;
                let c3 = 0.5 * (d - a) + 1.5 * (b - cc);
                ((c3 * f + c2) * f + c1) * f + b
            };
            let mut pk = 0.0f32;
            for j in 0..m {
                let fj = j as f32 * inv;
                let pre = pre0 + (pre1 - pre0) * fj;
                let mut yl = 0.0;
                let mut yr = 0.0;
                for tap in taps.iter().take(players) {
                    let dly = pre + tap.1 + (tap.2 - tap.1) * fj;
                    // Position `j - dly` relative to the slice's start.
                    let x = read(tap.0, j as f32 - dly.max(0.0));
                    let g = &tap.3;
                    yl += x * (g[0] + (g[2] - g[0]) * fj);
                    yr += x * (g[1] + (g[3] - g[1]) * fj);
                }
                if echo_on {
                    for e in echoes.iter() {
                        let x = read(0, j as f32 - pre - (e.0 + (e.1 - e.0) * fj));
                        let g = &e.2;
                        yl += x * (g[0] + (g[2] - g[0]) * fj);
                        yr += x * (g[1] + (g[3] - g[1]) * fj);
                    }
                }
                for (ch, y) in [(0usize, &mut yl), (1usize, &mut yr)] {
                    let s = &mut pad.lp[ch];
                    s[0] += (*y - s[0]) * c;
                    s[1] += (s[0] - s[1]) * c;
                    *y = s[1];
                }
                let g = lv0 + (lv1 - lv0) * fj;
                let (ol, or) = (yl * g, yr * g);
                pk = pk.max(ol.abs()).max(or.abs());
                self.padout[0][j] = ol;
                self.padout[1][j] = or;
            }
            pad.light = pad.light.max((pk * 2.0).min(1.0) * 0.8);
            // ------------------------------------------ out and sends
            let ra0 = (sm0[1] + 0.5 * d0).min(1.2);
            let ra1 = (sm1[1] + 0.5 * d1).min(1.2);
            let (rb0, rb1) = (sm0[2], sm1[2]);
            for j in 0..m {
                let fj = j as f32 * inv;
                let ra = ra0 + (ra1 - ra0) * fj;
                let rb = rb0 + (rb1 - rb0) * fj;
                let (ol, or) = (self.padout[0][j], self.padout[1][j]);
                self.send_a[0][j] += ol * ra;
                self.send_a[1][j] += or * ra;
                self.send_b[0][j] += ol * rb;
                self.send_b[1][j] += or * rb;
            }
            let own = now.own_out && p < aux.len();
            if own {
                let b = &mut aux[p];
                for j in 0..m {
                    b.0[at + j] += self.padout[0][j];
                    b.1[at + j] += self.padout[1][j];
                }
            } else {
                for j in 0..m {
                    self.mix[0][j] += self.padout[0][j];
                    self.mix[1][j] += self.padout[1][j];
                }
            }
        }
        self.wpos = (w0 + m) & mask;
        // ---------------------------------------------- the master chain
        let (ml, mr) = self.mix.split_at_mut(1);
        let (al, ar) = self.send_a.split_at(1);
        let (bl, br) = self.send_b.split_at(1);
        self.master.process(
            v,
            self.bpm,
            self.beats,
            self.bar_beats,
            &mut ml[0][..m],
            &mut mr[0][..m],
            (&al[0][..m], &ar[0][..m]),
            (&bl[0][..m], &br[0][..m]),
        );
        l[at..at + m].copy_from_slice(&self.mix[0][..m]);
        r[at..at + m].copy_from_slice(&self.mix[1][..m]);
    }
}

/// The first line of the grid `origin + k * int` after `x` (beats).
fn line_after(origin: f64, int: f64, x: f64) -> f64 {
    origin + (((x - origin) / int).floor() + 1.0) * int
}

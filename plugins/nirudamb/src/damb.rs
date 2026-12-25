//! The instrument: six channels, the master bus, MIDI (keys, keyswitches,
//! controllers, MIDI learn, program changes), scenes with their morphs and
//! patch changes.
//!
//! Two sets of channels ("cores"): a patch change hands the playing core to
//! its tail (its notes are released and it rings out with the values it
//! had) and the other core takes the new patch and the keys still held. The
//! master bus is shared, so the reverb and the echoes carry across. Both
//! cores, every engine and every buffer exist from the start: a patch or
//! scene change allocates nothing, reads no file and takes no lock (the
//! hand-off from the loader is a `try_lock`).
//!
//! Work is done in chunks of `CHUNK` samples counted from the start of the
//! sound, never from block borders, so a render repeats exactly.
use crate::channel::{ChCtx, Channel, Ev, CHUNK};
use crate::harmony::{self, KeyRule, NoteMap, Scale, MAX_MAP};
use crate::live::{self, Bank, Handoff, RecBuf};
use crate::master::Master;
use crate::params::*;
use crate::pulse::{Meter, Pulse};
use crate::ritual::{self, Ramp, Setup, Shape, State as RState, PULSE_T, TARGETS};
use niruaudio::dsp::db_to_gain;
use niruaudio::plugin::{Note, NoteKind, Transport};
use niruaudio::shared::Shared;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// Events for one channel in one chunk: all 128 keys off and on, and more.
const MAX_EV: usize = 320;

/// Keyswitch actions, by offset in the two-octave zone.
pub const KS_NAMES: [&str; KS_KEYS] = [
    "Scene 1",
    "Scene 2",
    "Scene 3",
    "Scene 4",
    "Scene 5",
    "Scene 6",
    "Scene 7",
    "Scene 8",
    "Scene back",
    "Scene next",
    "Patch back",
    "Patch next",
    "Mute 1",
    "Mute 2",
    "Mute 3",
    "Mute 4",
    "Mute 5",
    "Mute 6",
    "Source 1",
    "Source 2",
    "Source 3",
    "Source 4",
    "Source 5",
    "Source 6",
    "PULSE run",
    "PULSE fill",
    "PULSE mute",
    "PULSE variation",
];

/// MIDI learn targets beyond the parameters (high ids).
pub const LEARN_PATCH_NEXT: u32 = 0xfff0;
pub const LEARN_PATCH_BACK: u32 = 0xfff1;
pub const LEARN_SCENE_NEXT: u32 = 0xfff2;
pub const LEARN_SCENE_BACK: u32 = 0xfff3;
pub const LEARN_PANIC: u32 = 0xfff4;

/// Scope slots the editor reads (meters, state).
#[path = "damb_memory.rs"]
mod memory;
pub use memory::{LEARN_GEST, LEARN_LOOP, LEARN_LOOP_CLEAR};

pub mod scope {
    /// Per channel: level, peak, activity (held keys), evolve 0..4.
    pub const CH: usize = 0;
    pub const CH_STRIDE: usize = 8;
    pub const MASTER_L: usize = 48;
    pub const MASTER_R: usize = 49;
    pub const REDUCTION: usize = 50;
    /// Morph progress 0..1 (1 when done) and its target scene.
    pub const MORPH: usize = 51;
    pub const MORPH_TO: usize = 52;
    pub const BPM: usize = 53;
    pub const BEATS: usize = 54;
    /// Patches in the bank, and notes seen (activity counter).
    pub const BANK_LEN: usize = 55;
    pub const NOTE_ACT: usize = 56;
    /// The parameter waiting for MIDI learn (+1, 0 = none), set by the
    /// editor.
    pub const LEARN: usize = 57;
    /// Last controller seen (number + 1) for the learn display.
    pub const LAST_CC: usize = 58;
    pub const TAIL: usize = 59;
    pub const LEN: usize = 64;
    // 0.19 (after the editor's page slots, 64..72):
    /// Resample: `live::RS_*` state and progress 0..1.
    pub const RS_STATE: usize = 72;
    pub const RS_PROGRESS: usize = 73;
    /// Keys held (from any source): eight slots of 16 keys as bits.
    pub const KEYS: usize = 74;
    /// The channel waiting to learn a trigger (+1, 0 = none), set by the
    /// editor.
    pub const LEARN_TRIG: usize = 82;
    /// Input level (peak, linear) and the gate's state (1 open).
    pub const IN_LEVEL: usize = 83;
    pub const IN_GATE_OPEN: usize = 84;
    /// Triggers on (a bit per channel).
    pub const TRIG_ON: usize = 85;
    /// Master freeze level 0..1 (the hold fading in and out).
    pub const FREEZE_LEVEL: usize = 86;
    /// PULSE: 0 stopped, 1 running; the pattern playing (+1, 0 none); the
    /// step it is on (from its start); the beat in the bar; its meter;
    /// per voice the last hit (0..1, falling).
    pub const PULSE_RUN: usize = 87;
    pub const PULSE_PAT: usize = 88;
    pub const PULSE_K: usize = 89;
    pub const PULSE_BAR: usize = 90;
    pub const PULSE_METER: usize = 91;
    pub const PULSE_VLEV: usize = 92;
    /// The editor asks for a fill (1), PULSE takes it (0).
    pub const PULSE_FILL: usize = 100;
    /// The editor plays a PULSE voice: voice + 1 (0 none), its velocity.
    pub const PULSE_PLAY: usize = 101;
    pub const PULSE_PLAY_VEL: usize = 102;
    /// 0.20: the time signature PULSE and the bar lines follow
    /// (numerator, denominator), and PULSE's bar in its pass (1-based, 0
    /// stopped) and the pass's length in bars.
    pub const METER_NUM: usize = 104;
    pub const METER_DEN: usize = 105;
    pub const PULSE_BAR_NO: usize = 106;
    pub const PULSE_BARS: usize = 107;
    /// 0.21 RITUAL: on (1) or off; seconds into the arc and the arc's
    /// length; the arc's level 0..1; seconds to the next change (-1: none
    /// planned); the scene it morphs to then (+1, 0 none); the channels
    /// (bits 0..5, PULSE bit 6) it fades in and out then; the fade gain
    /// it holds on each channel and PULSE now (7 slots); seconds left of
    /// a hand's hold (a scene or a strip moved by hand).
    pub const RIT_ON: usize = 108;
    pub const RIT_POS: usize = 109;
    pub const RIT_LEN: usize = 110;
    pub const RIT_LEVEL: usize = 111;
    pub const RIT_NEXT: usize = 112;
    pub const RIT_NEXT_SCENE: usize = 113;
    pub const RIT_NEXT_IN: usize = 114;
    pub const RIT_NEXT_OUT: usize = 115;
    pub const RIT_GAIN: usize = 116;
    pub const RIT_HOLD: usize = 123;
    /// KEY: the harmonic drift now and next (scale steps + 16), the
    /// ritual's own chord root (MIDI note + 1, 0 none).
    pub const KEY_SHIFT: usize = 124;
    pub const RIT_NEXT_SHIFT: usize = 125;
    pub const RIT_ROOT: usize = 126;
    /// 0.22 loopers: per looper its phase (0 empty, 1 waiting for its
    /// buffer or the bar line, 2 recording, 3 playing, 4 cued, 5
    /// stopped), progress through the loop 0..1, passes, peak and length
    /// (seconds); the editor's presses (bit c: press looper c, bit c + 8:
    /// clear it); the loopers asking the loader for a buffer (bits).
    pub const LOOP_PHASE: usize = 150;
    pub const LOOP_POS: usize = 156;
    pub const LOOP_PASS: usize = 162;
    pub const LOOP_PEAK: usize = 168;
    pub const LOOP_LEN: usize = 174;
    pub const LOOP_PRESS: usize = 180;
    pub const LOOP_WANT: usize = 181;
    /// DESCENT: the amount laid over now, and whether the patch has its
    /// own mapping (1) or the factory one.
    pub const DESC_AMOUNT: usize = 182;
    pub const DESC_USER: usize = 183;
    /// Gestures: the editor's commands (`descent::G_*`), each gesture's
    /// state (0 idle, 1 armed, 2 recording, 3 playing, 4 overdub) and
    /// where it is in its loop 0..1.
    pub const GEST_CMD: usize = 184;
    pub const GEST_STATE: usize = 188;
    pub const GEST_POS: usize = 192;
    /// 0.23 REGISTER: the app's default register (semitones or steps as
    /// its unit says), its unit, ceiling and floor (MIDI notes), set by
    /// the loader from the app's settings; the register in force now
    /// (semitones, after RITUAL's sink and DESCENT) and the sink now.
    pub const REG_DEF_AMOUNT: usize = 196;
    pub const REG_DEF_UNIT: usize = 197;
    pub const REG_DEF_CEIL: usize = 198;
    pub const REG_DEF_FLOOR: usize = 199;
    pub const REG_NOW: usize = 200;
    pub const REG_SINK_NOW: usize = 201;
    /// 0.23 kits: samples that are missing (bits 0..7 PULSE pads, 8..13
    /// channels), the layers each pad's round robin has (8 slots) and the
    /// layer each pad played last (8 slots).
    pub const PAD_MISSING: usize = 202;
    pub const PAD_LAYERS: usize = 203;
    pub const PAD_LAYER_NOW: usize = 211;
    /// 0.23 loops kept in the plugin's state: per looper a counter the
    /// engine bumps when its loop changed (recorded, overdubbed, worn by
    /// a pass, cleared); the loopers whose snapshot the loader wants
    /// (bits), and the snapshot copy's progress.
    pub const LOOP_GEN: usize = 219;
    pub const LOOP_SNAP_WANT: usize = 225;
    pub const LOOP_SNAP_POS: usize = 226;
    /// 0.23 ambience: a spare slot per channel for the layer's display.
    pub const AMB_SHOW: usize = 227;
    pub const END: usize = 236;
}

/// Where a note came from, for routing: `targets` bits (channels 0..5,
/// bit 6 PULSE, bit 7 the global controls) and a source id (device and MIDI channel)
/// so a note's off reaches the channels its on went to.
pub const TARGET_ALL: u32 = 0xff;
/// The source id of notes played in the editor.
pub const SRC_EDITOR: u16 = 0xffff;
/// Velocity of the notes RITUAL holds.
const RIT_VEL: f32 = 0.7;
/// Phrases a hand's move holds RITUAL off a strip or the scene.
const HAND_PHRASES: f64 = 2.0;
/// Notes the app may route in one block.
pub const MAX_ROUTED: usize = 1024;

/// A trigger (`TRIG_BASE` data words): word 0 is
/// on << 31 | kind << 28 | number << 16 | (MIDI channel + 1) << 8 | threshold,
/// word 1 is toggle << 16 | velocity << 8 | key.
pub const TRIG_CC: u32 = 1;

/// Whether NIRUDAMB's own MIDI learn owns controller `cc` (it waits to
/// learn one, learned it, or a trigger listens to it): then a hardware
/// knob's controller (`niruaudio::hw`) keeps that job. Lock-free.
pub fn learn_owns(shared: &Shared, cc: u8) -> bool {
    let sc = |i: usize| shared.scope.get(i).map_or(0.0, |x| x.get());
    if sc(scope::LEARN) > 0.0 || sc(scope::LEARN_TRIG) > 0.0 {
        return true;
    }
    let learned = (0..LEARN_SLOTS).any(|k| {
        let w = shared.data_get(LEARN_BASE + k);
        w != 0 && w >> 16 == cc as u32 + 1
    });
    learned
        || (0..TRIG_COUNT).any(|c| {
            let w = shared.data_get(TRIG_BASE + c * TRIG_WORDS);
            w >> 31 != 0 && (w >> 28) & 7 == TRIG_CC && ((w >> 16) & 0x7f) as u8 == cc
        })
}
pub const TRIG_NOTE: u32 = 2;
pub const TRIG_PROGRAM: u32 = 3;

pub fn trigger_word(kind: u32, number: u8, chan: Option<u8>, threshold: u8) -> u32 {
    1 << 31
        | (kind & 7) << 28
        | (number as u32) << 16
        | chan.map(|c| c as u32 + 1).unwrap_or(0) << 8
        | threshold as u32 & 0x7f
}

/// More host changes than this in one block are a bulk set (see `process`).
const BULK: usize = 8;

/// An old patch's tail plays as it is for TAIL_HOLD seconds, then fades
/// to -80 dB at TAIL_MAX.
const TAIL_HOLD: f32 = 3.0;
const TAIL_MAX: f32 = 7.0;
/// All sound off fades the output to silence over this (seconds).
const HUSH_S: f32 = 0.005;

pub struct Damb {
    sr: f32,
    pub cores: [Box<[Channel; CHANNELS]>; 2],
    pub active: usize,
    /// The core playing out a previous patch, if any.
    pub tail: bool,
    tail_age: usize,
    pub master: Master,
    pub vals: Vec<f32>,
    tail_vals: Vec<f32>,
    /// The values as last written or seen (to notice the user taking over
    /// a morphing control).
    seen: Vec<f32>,
    morph_on: bool,
    morph_from: [f32; SCENE_ALL],
    morph_to: [f32; SCENE_ALL],
    morph_skip: [bool; SCENE_ALL],
    /// The patch's own values of the 0.19 scene rows (`SCENE2_IDS`): where
    /// a scene leaves a row to the patch, a morph goes back to this. It
    /// follows the patch, a restored state and every hand or host move of
    /// a row the current scene does not hold.
    scene2_base: [f32; SCENE2_LEN],
    morph_pos: f64,
    morph_len: f64,
    morph_scene: usize,
    scene_seen: usize,
    patch_seen: usize,
    pub bank: Option<Arc<Bank>>,
    hand: Arc<Handoff>,
    pub(crate) shared: Arc<Shared>,
    /// Played keys down (before key ranges) and their velocities.
    down: [bool; 128],
    down_vel: [f32; 128],
    /// Play the held keys on the new core at the next chunk.
    retrigger: bool,
    counter: u64,
    free_beats: f64,
    /// This block's bar grid and time signature (the host's, else 4/4).
    meter: Meter,
    tsig: (u32, u32),
    /// Chunk event lists per channel (active core) and for the tail.
    ev: [[(u32, Ev); MAX_EV]; CHANNELS],
    nev: [usize; CHANNELS],
    main: [[f32; CHUNK]; 2],
    sa: [[f32; CHUNK]; 2],
    sb: [[f32; CHUNK]; 2],
    tmp: [[f32; CHUNK]; 2],
    pub own: [[[f32; CHUNK]; 2]; CHANNELS],
    pub any_sound: bool,
    last_cc: [f32; 128],
    pub notes_seen: u32,
    /// Panic asked from outside a block (the standalone app's button).
    pub panic_pending: bool,
    last_beats: f64,
    pub seed_now: u32,
    /// The source that started each key on each channel (0 = none).
    note_src: [[u16; 128]; CHANNELS],
    /// Routing of this block's notes (the app's devices): `targets[i]`
    /// for `notes[i]`, low 8 bits the targets, the next 16 the source.
    /// Empty: every note to every target (the plugin).
    pub routed: [u32; MAX_ROUTED],
    pub nrouted: usize,
    // Triggers.
    trig_on: [bool; CHANNELS],
    trig_last: [f32; TRIG_COUNT],
    // The audio input after gain and gate (one chunk).
    in_l: [f32; CHUNK],
    in_r: [f32; CHUNK],
    gate_env: f32,
    gate_gain: f32,
    in_peak: f32,
    // Resample.
    rec: Option<Box<RecBuf>>,
    recording: bool,
    rec_back: Option<Box<RecBuf>>,
    loop_start: [bool; CHANNELS],
    /// The rhythm channel.
    pub pulse: Box<Pulse>,
    /// The standalone app (PULSE runs on its own clock), taken when made.
    pub standalone: bool,
    /// Load this patch of the next bank that arrives (the app opened with
    /// a set list plays its first patch).
    pub load_on_bank: Option<usize>,
    /// KEY: the notes each held key plays per channel and their owners.
    pub nmap: Box<NoteMap>,
    /// REGISTER's live state (0.23): RITUAL's sink, DESCENT's steps.
    pub reg: crate::register::Live,
    /// The rule the held notes were mapped with.
    rule: KeyRule,
    /// A scene change asked to take this many beats (RITUAL's morphs).
    morph_override: Option<f64>,
    /// RITUAL's running state.
    pub rit: Box<Rit>,
    /// The loopers, DESCENT and the gestures (0.22).
    pub mem: Box<memory::Memory>,
    // 0.21 stems (the standalone app's stem recorder, `crate::stems`).
    /// The stem buffers of the last block (None: no stem recorder; filled
    /// only while `on`).
    pub stems: Option<Box<crate::stems::StemBufs>>,
    /// The first bar line in the last block (samples in), if any.
    pub bar_in_block: Option<usize>,
    /// All sound off (CC 120): samples left of the fade to silence (0:
    /// none), after which every voice and tail starts afresh.
    hush: u32,
}

/// RITUAL while it runs (the decisions are in `ritual.rs`).
pub struct Rit {
    /// Running now (switched on and the clock moving).
    pub active: bool,
    /// Switched on at the last chunk.
    was_on: bool,
    /// The host's transport was playing at the last chunk.
    was_playing: bool,
    /// Beats into the arc (the app counts; a host's song position minus
    /// `origin`).
    pub pos: f64,
    origin: f64,
    /// Beats that always run (the fades glide on them).
    pub(crate) clock: f64,
    /// The phrase it is in (u64::MAX: none yet).
    pub k: u64,
    pub st: RState,
    pub next: RState,
    setup: Option<Setup>,
    pub shape: Shape,
    pub ramps: [Ramp; TARGETS],
    /// `clock` until which a hand's move keeps RITUAL off a strip.
    hand: [f64; TARGETS],
    hand_scene: f64,
    /// RITUAL is changing the scene itself.
    acting: bool,
    /// The arc ended and moved to the next patch.
    ended: bool,
    /// Its notes are off until the next phrase (a panic).
    hushed: bool,
    /// The notes it holds per channel.
    pub notes: [[u8; MAX_MAP]; CHANNELS],
    pub nnotes: [u8; CHANNELS],
    /// What the held notes were worked out from.
    voiced: u64,
    /// Seconds to the next phrase (for the displays).
    next_s: f32,
}

impl Rit {
    fn new() -> Rit {
        Rit {
            active: false,
            was_on: false,
            was_playing: false,
            pos: 0.0,
            origin: 0.0,
            clock: 0.0,
            k: u64::MAX,
            st: RState {
                scene: 0,
                on: 0x7f,
                shift: 0,
                since: 0,
            },
            next: RState {
                scene: 0,
                on: 0x7f,
                shift: 0,
                since: 0,
            },
            setup: None,
            shape: Shape::default(),
            ramps: [Ramp::ONE; TARGETS],
            hand: [0.0; TARGETS],
            hand_scene: 0.0,
            acting: false,
            ended: false,
            hushed: false,
            notes: [[0; MAX_MAP]; CHANNELS],
            nnotes: [0; CHANNELS],
            voiced: 0,
            next_s: -1.0,
        }
    }
}

impl Damb {
    #[cfg(test)]
    pub fn hand_rooms(&self) -> u32 {
        self.hand.rooms.load(Ordering::Acquire)
    }

    pub fn new(sr: f32, shared: Arc<Shared>, hand: Arc<Handoff>) -> Self {
        // REGISTER: the shipped default until the loader reads the app's
        // (a ceiling of 0 is never set: the slots are fresh).
        if shared.scope.len() >= scope::END && shared.scope[scope::REG_DEF_CEIL].get() == 0.0 {
            crate::register::Defaults::BUILTIN.to_scope(&shared.scope);
        }
        let defaults: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
        let space = shared.get(SPACE) as usize;
        let mut d = Damb {
            sr,
            cores: [
                Box::new(std::array::from_fn(|i| Channel::new(sr, i))),
                Box::new(std::array::from_fn(|i| Channel::new(sr, i))),
            ],
            active: 0,
            tail: false,
            tail_age: 0,
            master: Master::new(sr),
            vals: defaults.clone(),
            tail_vals: defaults.clone(),
            seen: defaults,
            morph_on: false,
            morph_from: [0.0; SCENE_ALL],
            morph_to: [0.0; SCENE_ALL],
            morph_skip: [false; SCENE_ALL],
            scene2_base: std::array::from_fn(|k| PARAMS[SCENE2_IDS[k]].default),
            morph_pos: 0.0,
            morph_len: 0.0,
            morph_scene: 0,
            scene_seen: usize::MAX,
            patch_seen: usize::MAX,
            bank: None,
            hand,
            shared,
            down: [false; 128],
            down_vel: [0.0; 128],
            retrigger: false,
            counter: 0,
            free_beats: 0.0,
            meter: Meter::default(),
            tsig: (4, 4),
            ev: [[(0, Ev::AllOff); MAX_EV]; CHANNELS],
            nev: [0; CHANNELS],
            main: [[0.0; CHUNK]; 2],
            sa: [[0.0; CHUNK]; 2],
            sb: [[0.0; CHUNK]; 2],
            tmp: [[0.0; CHUNK]; 2],
            own: [[[0.0; CHUNK]; 2]; CHANNELS],
            any_sound: false,
            last_cc: [-1.0; 128],
            notes_seen: 0,
            panic_pending: false,
            last_beats: 0.0,
            seed_now: 1,
            note_src: [[0; 128]; CHANNELS],
            routed: [0; MAX_ROUTED],
            nrouted: 0,
            trig_on: [false; CHANNELS],
            trig_last: [0.0; TRIG_COUNT],
            in_l: [0.0; CHUNK],
            in_r: [0.0; CHUNK],
            gate_env: 0.0,
            gate_gain: 0.0,
            in_peak: 0.0,
            rec: None,
            recording: false,
            rec_back: None,
            loop_start: [false; CHANNELS],
            pulse: Box::new(Pulse::new(sr)),
            standalone: crate::STANDALONE.load(Ordering::Relaxed),
            load_on_bank: None,
            nmap: Box::new(NoteMap::new()),
            reg: crate::register::Live::default(),
            rule: KeyRule::OFF,
            morph_override: None,
            rit: Box::new(Rit::new()),
            mem: memory::Memory::new(sr),
            stems: None,
            bar_in_block: None,
            hush: 0,
        };
        // The room the patch starts with, here: a patch then renders the
        // same from the first block, and other rooms wait to be chosen.
        if d.master.x.prebuild_room(space) {
            d.hand.rooms.fetch_or(1 << (space - 1), Ordering::AcqRel);
        }
        d
    }

    pub fn reset(&mut self) {
        let seed = self.seed();
        for core in self.cores.iter_mut() {
            for c in core.iter_mut() {
                c.reset(seed);
            }
        }
        self.tail = false;
        self.master.reset();
        self.morph_on = false;
        self.down = [false; 128];
        self.note_src = [[0; 128]; CHANNELS];
        self.trig_on = [false; CHANNELS];
        self.counter = 0;
        self.free_beats = 0.0;
        self.any_sound = false;
        self.gate_env = 0.0;
        self.gate_gain = 0.0;
        self.pulse.reset();
        self.nmap.clear();
        *self.rit = Rit::new();
        for c in 0..CHANNELS {
            self.mem.loops[c].clear();
            self.mem.seen[c] = crate::looper::L_EMPTY;
        }
        self.mem.gest = Default::default();
    }

    fn seed(&self) -> u32 {
        self.vals[SEED] as u32 + 1
    }

    /// Nothing sounds anywhere.
    pub fn idle(&self) -> bool {
        self.cores.iter().all(|core| core.iter().all(|c| c.idle())) && self.pulse.idle()
    }

    /// The longest tail (seconds) of what may sound.
    pub fn tail_s(&self) -> f32 {
        let mut rel = 0.0f32;
        for c in 0..CHANNELS {
            rel = rel.max(self.vals[ch(c, C_RELEASE)] * 0.001);
        }
        (rel + Master::tail_s(&self.vals) + 1.0).max(Pulse::tail_s(&self.vals))
    }

    /// Set a parameter from inside the instrument (keyswitch, morph,
    /// learn, patch): the working value now, the host and editor after.
    /// The engine changes a parameter itself (a morph, a keyswitch, a
    /// patch). `seen` keeps the host's last value, so a host that hands
    /// back a stale value (a later slice of the same block) changes nothing.
    fn perform(&mut self, i: usize, v: f32) {
        let v = PARAMS[i].sanitize(v);
        self.vals[i] = v;
        self.shared.set_from_audio(i, v);
    }

    /// Key `k` plays on some channel (a note on that has not ended).
    pub fn key_held(&self, k: u8) -> bool {
        self.down[k as usize & 127]
    }

    /// Rendering faster than real time: wait (at most 30 s) until the
    /// loader has put in everything the settings ask for (samples, the
    /// bank, pads, the Space room, kept loops), so a render right after
    /// opening a project has them from the first block (1.6.3).
    fn wait_offline(&self) {
        let (h, sh) = (&self.hand, &self.shared);
        if !h.served.load(Ordering::Acquire) {
            return;
        }
        niruaudio::settle::wait(|| {
            h.settled.is(live::settle_print(sh)) || h.stop.load(Ordering::Acquire)
        });
    }

    fn take_inbox(&mut self, offline: bool) {
        if !self.hand.pending.load(Ordering::Acquire) {
            return;
        }
        // A second handle (no allocation), so the lock does not hold `self`.
        let hand = self.hand.clone();
        let mut inbox = match hand.inbox.try_lock() {
            Ok(i) => i,
            // Offline the loader's brief hold is waited out, so what is
            // in the inbox is taken in this block in every render.
            Err(_) if offline => {
                let mut got = None;
                niruaudio::settle::wait_for(std::time::Duration::from_secs(1), || {
                    got = hand.inbox.try_lock().ok();
                    got.is_some()
                });
                match got {
                    Some(i) => i,
                    None => return,
                }
            }
            Err(_) => return,
        };
        if let Some(b) = inbox.bank.take() {
            if inbox.trash.len() < inbox.trash.capacity() {
                if let Some(old) = self.bank.replace(b) {
                    inbox.trash.push(old);
                }
                self.patch_seen = self.vals[PATCH] as usize;
                if let Some(i) = self.load_on_bank.take() {
                    let n = self.bank.as_ref().map_or(0, |b| b.patches.len());
                    if i < n {
                        self.perform(PATCH, i as f32);
                        self.patch_seen = i;
                        self.patch_change(i);
                    }
                }
            } else {
                // No room to give the old bank back yet: next time.
                inbox.bank = Some(b);
                return;
            }
        }
        self.loops_inbox(&mut inbox);
        for v in 0..PULSE_VOICES {
            if let Some(s) = inbox.pulse_samples[v].take() {
                self.pulse.sample_changed(v);
                self.pulse.samples[v] = s;
            }
        }
        for c in 0..CHANNELS {
            if let Some(s) = inbox.samples[c].take() {
                self.cores[self.active][c].smp.data = s;
            }
            if std::mem::take(&mut inbox.resampled[c]) {
                // A fresh loop: the channel plays it, latched at its own
                // pitch, from the next bar.
                self.perform(ch(c, C_SOURCE), SRC_SAMPLE as f32);
                self.perform(ch(c, C_VOICE), crate::sampler::FIXED as f32);
                self.perform(ch(c, C_CHARACTER), 0.0);
                self.perform(ch(c, C_PLAY), 1.0);
                self.perform(ch(c, C_MUTE), 0.0);
                self.perform(cx(c, CX_STRETCH), 1.0);
                self.loop_start[c] = true;
            }
        }
        // The Space room: old ones to the bin, a new one when the last
        // change is done.
        for slot in self.master.x.space_trash.iter_mut() {
            if slot.is_some() && inbox.space_trash.len() < inbox.space_trash.capacity() {
                if let Some(old) = slot.take() {
                    inbox.space_trash.push(old);
                }
            }
        }
        if !self.master.x.space_busy() {
            if let Some(sp) = inbox.space.take() {
                self.master.x.set_space(sp);
            }
        }
        if !self.master.x.space_busy() {
            if let Some((k, c)) = inbox.room.take() {
                self.master.x.add_room(k, c);
            }
        }
        if let Some(r) = inbox.rec.take() {
            if let Some(old) = self.rec.replace(r) {
                // A second arm: give the first back unused.
                let mut old = old;
                old.used = 0;
                inbox.rec_done = Some(old);
            }
            self.recording = false;
        }
        if inbox.rec_done.is_none() {
            if let Some(b) = self.rec_back.take() {
                inbox.rec_done = Some(b);
            }
        }
        let more = self.rec_back.is_some()
            || self.master.x.space_busy()
            || inbox.space.is_some()
            || inbox.room.is_some();
        self.hand.pending.store(more, Ordering::Release);
    }

    /// Switch to patch `idx` of the bank: the playing core rings out, the
    /// other takes the patch and the keys still held.
    fn patch_change(&mut self, idx: usize) {
        let Some(bank) = self.bank.clone() else {
            return;
        };
        let Some(p) = bank.patches.get(idx) else {
            return;
        };
        let old = self.active;
        for c in self.cores[old].iter_mut() {
            c.release_all();
        }
        // The new core starts empty: the held keys and RITUAL's notes are
        // played on it again (`retrigger`, `ritual_voice`).
        self.nmap.clear();
        self.rit.nnotes = [0; CHANNELS];
        self.rit.voiced = 0;
        // RITUAL looks at the new patch's scenes from where it is.
        self.rit.k = u64::MAX;
        self.rit.setup = None;
        self.tail_vals.copy_from_slice(&self.vals);
        self.trig_on = [false; CHANNELS];
        self.tail = true;
        self.tail_age = 0;
        self.active = 1 - old;
        let seed = p.values.get(SEED).map(|s| *s as u32 + 1).unwrap_or(1);
        for (k, c) in self.cores[self.active].iter_mut().enumerate() {
            c.reset(seed);
            c.smp.data = p.samples[k].clone();
        }
        for v in 0..PULSE_VOICES {
            let same = match (&self.pulse.samples[v], &p.pulse_samples[v]) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if !same {
                self.pulse.sample_changed(v);
                self.pulse.samples[v] = p.pulse_samples[v].clone();
            }
        }
        for i in 0..COUNT {
            if PARAMS[i].keep || i == PATCH {
                continue;
            }
            let v = p.values.get(i).copied().unwrap_or(PARAMS[i].default);
            if PARAMS[i].sanitize(v) != self.vals[i] {
                self.perform(i, v);
            }
        }
        // The patch's scenes (MIDI learn belongs to the rig and stays).
        // An older patch has no 0.19 scene rows: its scenes leave them all
        // to the patch.
        for i in (0..LEARN_BASE).chain(PULSE_MAP..DATA_LEN) {
            let w = p.data.as_ref().and_then(|d| d.get(i).copied()).unwrap_or(0);
            self.shared.data_set(i, w);
        }
        self.scene2_base_all();
        let b = self.mem.beats;
        self.gest_patch(b);
        self.retrigger = true;
        // The new patch starts on its scene 1 (the patch itself), without
        // a morph.
        self.morph_on = false;
        if self.vals[SCENE] != 0.0 {
            self.perform(SCENE, 0.0);
        }
        self.scene_seen = 0;
        self.hand.patch_now.store(idx as u32 + 1, Ordering::Release);
        self.hand.patch_gen.fetch_add(1, Ordering::AcqRel);
    }

    fn scene_word(&self, scene: usize, k: usize) -> u32 {
        self.shared.data_get(scene * SCENE_WORDS + k)
    }

    /// Scene `scene` holds its own value of `SCENE2_IDS[k]` (else the
    /// patch's value is used).
    fn scene2_holds(&self, scene: usize, k: usize) -> bool {
        scene < SCENE_COUNT
            && self.scene_word(scene, 0) != 0
            && self.shared.data_get(scene2_mask_word(scene, k / 32)) & (1 << (k % 32)) != 0
    }

    /// Every 0.19 scene row's patch value is the value it has now.
    fn scene2_base_all(&mut self) {
        for (k, id) in SCENE2_IDS.iter().enumerate() {
            self.scene2_base[k] = self.vals[*id];
        }
    }

    /// Parameter `id` was moved by hand or by the host: when it is a 0.19
    /// scene row the current scene does not hold, the move is the patch's.
    fn scene2_take(&mut self, id: usize) {
        let slot = SCENE_SLOT[id] as usize;
        if slot <= SCENE_LEN {
            return;
        }
        let k = slot - 1 - SCENE_LEN;
        if !self.scene2_holds(self.scene_seen, k) {
            self.scene2_base[k] = self.vals[id];
        }
    }

    /// The id of entry `k` of the `SCENE_ALL` order.
    #[inline]
    fn scene_id(k: usize) -> usize {
        if k < SCENE_LEN {
            SCENE_IDS[k]
        } else {
            SCENE2_IDS[k - SCENE_LEN]
        }
    }

    /// Start a morph to `scene` (when it was stored).
    fn scene_change(&mut self, scene: usize, bpm: f64) {
        self.scene_seen = scene;
        let over = self.morph_override.take();
        if !self.rit.acting && self.rit.active {
            // A scene chosen by hand: RITUAL takes it and waits.
            self.rit.st.scene = scene as u8;
            self.rit.hand_scene = self.rit.clock + self.hold_beats();
        }
        if self.scene_word(scene, 0) == 0 {
            return;
        }
        self.morph_scene = scene;
        for k in 0..SCENE_ALL {
            let id = Self::scene_id(k);
            self.morph_from[k] = self.vals[id];
            self.morph_to[k] = if k < SCENE_LEN {
                f32::from_bits(self.scene_word(scene, k + 1))
            } else {
                let k2 = k - SCENE_LEN;
                if self.scene2_holds(scene, k2) {
                    f32::from_bits(self.shared.data_get(scene2_value_word(scene, k2)))
                } else {
                    self.scene2_base[k2]
                }
            };
            self.morph_skip[k] = false;
            if !self.morph_to[k].is_finite() {
                self.morph_skip[k] = true;
            }
        }
        let beats = over
            .unwrap_or_else(|| MORPH_BEATS[(self.vals[MORPH] as usize).min(MORPH_BEATS.len() - 1)]);
        self.morph_len = beats;
        self.morph_pos = 0.0;
        self.morph_on = true;
        let _ = bpm;
        if beats <= 0.0 {
            self.morph_step(0.0);
        }
    }

    /// Advance the morph by `beats`.
    ///
    /// Continuous rows glide on an S-curve. Choices switch at one point:
    /// a mute (the channels' and PULSE's) unmutes at the morph's start and
    /// mutes at its end; the other 0.19 choices (FX type, Freeze, Space
    /// room, Breath Rate, PULSE FX) switch at the start, except a switch to
    /// their first entry ("Off"), which waits for the end, so an effect
    /// being turned off is heard while its amounts glide down. The FX slot,
    /// Freeze and Space fade on a switch, so neither clicks.
    fn morph_step(&mut self, beats: f64) {
        if !self.morph_on {
            return;
        }
        self.morph_pos += beats;
        let t = if self.morph_len <= 0.0 {
            1.0
        } else {
            (self.morph_pos / self.morph_len).min(1.0)
        } as f32;
        // An S-curve: gentle at both ends.
        let s = t * t * (3.0 - 2.0 * t);
        for k in 0..SCENE_ALL {
            if self.morph_skip[k] {
                continue;
            }
            let id = Self::scene_id(k);
            let (a, b) = (self.morph_from[k], self.morph_to[k]);
            let v = if PARAMS[id].is_stepped() {
                let at_end = if k < SCENE_LEN || id == P_MUTE {
                    // Mutes: a channel the scene brings in is unmuted at
                    // the start, one it takes out is muted at the end, so
                    // the two cross over the morph.
                    b > a
                } else {
                    b == 0.0 && a != 0.0
                };
                if at_end && t < 1.0 {
                    a
                } else {
                    b
                }
            } else {
                a + (b - a) * s
            };
            if v != self.vals[id] {
                self.perform(id, v);
            }
        }
        if t >= 1.0 {
            self.morph_on = false;
        }
    }

    /// The user (or host) moved a control during a morph: it is theirs.
    /// A parameter set by hand (a keyswitch, a learned controller) while a
    /// morph runs stays where the hand put it.
    fn leave_morph(&mut self, id: usize) {
        if !self.morph_on {
            return;
        }
        let slot = SCENE_SLOT[id] as usize;
        if slot > 0 {
            self.morph_skip[slot - 1] = true;
        }
    }

    fn morph_release_taken(&mut self, values: &[f32]) {
        if !self.morph_on {
            return;
        }
        for k in 0..SCENE_ALL {
            let id = Self::scene_id(k);
            if (values[id] - self.seen[id]).abs() > 1e-5
                && (values[id] - self.vals[id]).abs() > 1e-5
            {
                self.morph_skip[k] = true;
            }
        }
    }

    /// Store the current values as scene `scene` (editor thread; an undo
    /// step that marks the project changed): the 0.18 rows and every 0.19
    /// row (the scene then holds them all).
    pub fn store_scene(shared: &Shared, scene: usize) {
        let base = scene * SCENE_WORDS;
        for (k, id) in SCENE_IDS.iter().enumerate() {
            shared.data_edit(base + 1 + k, shared.get(*id).to_bits());
        }
        for (k, id) in SCENE2_IDS.iter().enumerate() {
            shared.data_edit(scene2_value_word(scene, k), shared.get(*id).to_bits());
        }
        for w in 0..SCENE2_MASK {
            let bits = SCENE2_LEN - w * 32;
            let m = if bits >= 32 {
                u32::MAX
            } else {
                (1 << bits) - 1
            };
            shared.data_edit(scene2_mask_word(scene, w), m);
        }
        shared.data_edit(base, 1);
    }

    fn keyswitch(&mut self, off: usize, bpm: f64) {
        let bank_len = self.bank.as_ref().map(|b| b.patches.len()).unwrap_or(0);
        match off {
            0..=7 => {
                self.perform(SCENE, off as f32);
                self.scene_change(off, bpm);
            }
            8 | 9 => {
                let s = self.vals[SCENE] as usize;
                let n = if off == 8 { (s + 7) % 8 } else { (s + 1) % 8 };
                self.perform(SCENE, n as f32);
                self.scene_change(n, bpm);
            }
            10 | 11 => self.step_patch(if off == 10 { -1 } else { 1 }, bank_len),
            12..=17 => {
                let id = ch(off - 12, C_MUTE);
                let v = if self.vals[id] > 0.5 { 0.0 } else { 1.0 };
                self.leave_morph(id);
                self.perform(id, v);
                self.hand_touch(id);
            }
            24 => {
                let v = if self.vals[P_RUN] >= 0.5 { 0.0 } else { 1.0 };
                self.perform(P_RUN, v);
            }
            25 => self.pulse.fill_ask = true,
            26 => {
                let v = if self.vals[P_MUTE] > 0.5 { 0.0 } else { 1.0 };
                self.leave_morph(P_MUTE);
                self.perform(P_MUTE, v);
                self.scene2_take(P_MUTE);
                self.hand_touch(P_MUTE);
            }
            27 => {
                let v = if self.vals[P_VAR] as usize == 1 {
                    0.0
                } else {
                    1.0
                };
                self.perform(P_VAR, v);
            }
            18..=23 => {
                let c = off - 18;
                let id = ch(c, C_SOURCE);
                let has_sample = self.cores[self.active][c].smp.data.is_some();
                let mut s = (self.vals[id] as usize + 1) % SOURCES.len();
                if s == SRC_SAMPLE && !has_sample {
                    s += 1;
                }
                // The input is chosen, never stepped into: past it come
                // the ambience layers (0.23), then the drone again.
                if s == SRC_INPUT {
                    s = SRC_AMBIENCE;
                } else if s > SRC_AMBIENCE {
                    s = 0;
                }
                self.perform(id, s as f32);
            }
            _ => {}
        }
    }

    fn step_patch(&mut self, dir: i32, bank_len: usize) {
        if bank_len == 0 {
            return;
        }
        let p = self.vals[PATCH] as i32 + dir;
        let p = p.rem_euclid(bank_len as i32) as usize;
        self.perform(PATCH, p as f32);
        self.patch_seen = p;
        self.patch_change(p);
    }

    // ------------------------------------------------------------ KEY

    /// KEY as the parameters set it now, with the drift.
    fn key_rule(&self) -> KeyRule {
        self.key_rule_on((self.vals[K_ON] as u8).min(2))
    }

    /// KEY as `key_rule`, with KEY's mode `on` (RITUAL's own notes use the
    /// key even with KEY off), and REGISTER (0.23): the patch's or the
    /// app's register, RITUAL's sink and DESCENT's steps.
    fn key_rule_on(&self, on: u8) -> KeyRule {
        let scale = Scale::new(self.vals[K_ROOT] as usize, self.vals[K_MODE] as usize);
        let d = crate::register::base(
            &self.vals,
            crate::register::Defaults::from_scope(&self.shared.scope),
        );
        let sh = crate::register::shift(d, self.reg.sink + self.reg.desc, on > 0, scale.len());
        KeyRule {
            on,
            scale,
            chord: (self.vals[K_CHORD] as usize).min(harmony::CHORDS.len() - 1),
            shift: self.shift_now(),
            reg_semis: sh.semis,
            reg_steps: sh.steps,
            floor: d.floor,
            ceil: d.ceil,
        }
    }

    /// The harmonic drift now: RITUAL's while it runs, else the drift
    /// clock's (a move every few bars, from the seed and the bar number).
    fn shift_now(&self) -> i8 {
        let amount = self.vals[K_DRIFT] * 0.01;
        if amount <= 0.0 {
            return 0;
        }
        if self.rit.active {
            return self.rit.st.shift;
        }
        if self.vals[K_ON] < 0.5 {
            return 0;
        }
        let m = self.meter;
        let bar = ((self.last_beats - m.origin) / m.len.max(0.25))
            .floor()
            .max(0.0) as u64;
        harmony::drift_step(self.seed(), bar / harmony::drift_bars(amount), amount)
    }

    fn pitch_of(&self, c: usize) -> i32 {
        self.vals[ch(c, C_PITCH)] as i32 - 24
    }

    /// One more owner of note `o` on channel `c`: it starts with the first.
    fn note_up(&mut self, c: usize, at: u32, o: u8, vel: f32) {
        let n = &mut self.nmap.count[c][o as usize & 127];
        let start = *n == 0;
        *n = n.saturating_add(1);
        if start {
            self.push_ev(c, at, Ev::On(o, vel));
        }
    }

    /// One owner less: the note ends with the last.
    fn note_down(&mut self, c: usize, at: u32, o: u8) {
        let n = &mut self.nmap.count[c][o as usize & 127];
        if *n == 0 {
            return;
        }
        *n -= 1;
        if *n == 0 {
            self.push_ev(c, at, Ev::Off(o));
        }
    }

    /// Key `k` goes down on channel `c`: the notes KEY makes of it start.
    fn key_on(&mut self, c: usize, at: u32, k: u8, vel: f32) {
        let mut out = [0u8; MAX_MAP];
        let n = self.rule.map(k, self.pitch_of(c), &mut out);
        self.nmap.map[c][k as usize] = out;
        self.nmap.len[c][k as usize] = n as u8;
        for &o in &out[..n] {
            self.note_up(c, at, o, vel);
        }
    }

    /// Key `k` goes up on channel `c`.
    fn key_off(&mut self, c: usize, at: u32, k: u8) {
        let n = self.nmap.len[c][k as usize] as usize;
        let notes = self.nmap.map[c][k as usize];
        self.nmap.len[c][k as usize] = 0;
        for &o in &notes[..n] {
            self.note_down(c, at, o);
        }
    }

    /// Once a chunk: KEY's rule; when it changed (a drift move, the root,
    /// the mode or the chord), the held keys move to their new notes (the
    /// notes both have keep sounding) and PULSE's pitched voices follow.
    fn key_chunk(&mut self, _beats: f64) {
        // REGISTER (0.23): DESCENT's steps, then the rule.
        let depth = REG_DESC_STEPS[(self.vals[REG_DESC] as usize).min(REG_DESC_STEPS.len() - 1)];
        self.reg.desc = crate::register::descent_steps(self.mem.desc.amount, depth, self.reg.desc);
        let rule = self.key_rule();
        self.pulse.key = (rule.on > 0).then_some(rule.scale);
        self.pulse.reg = (rule.reg_semis as i32, rule.reg_steps as i32);
        let down =
            rule.reg_semis as i32 + rule.reg_steps as i32 * 12 / rule.scale.len().max(1) as i32;
        if self.shared.scope.len() >= scope::END {
            self.shared.scope[scope::REG_NOW].set(down as f32);
            self.shared.scope[scope::REG_SINK_NOW].set((self.reg.sink + self.reg.desc) as f32);
        }
        if rule == self.rule {
            return;
        }
        if self.retrigger {
            // A patch change in this chunk cleared the note map: the next
            // chunk plays the held keys again with the new rule (moving
            // them here as well would start them twice and leave one hung).
            return;
        }
        let old = self.rule;
        self.rule = rule;
        if old.identity() && rule.identity() {
            return;
        }
        for c in 0..CHANNELS {
            let pitch = self.pitch_of(c);
            for k in 0..128usize {
                if self.note_src[c][k] == 0 {
                    continue;
                }
                let mut out = [0u8; MAX_MAP];
                let n = rule.map(k as u8, pitch, &mut out);
                let was_n = self.nmap.len[c][k] as usize;
                let was = self.nmap.map[c][k];
                if was[..was_n] == out[..n] {
                    continue;
                }
                let vel = self.down_vel[k].max(0.05);
                for &o in &out[..n] {
                    if !was[..was_n].contains(&o) {
                        self.note_up(c, 0, o, vel);
                    }
                }
                for &o in &was[..was_n] {
                    if !out[..n].contains(&o) {
                        self.note_down(c, 0, o);
                    }
                }
                self.nmap.map[c][k] = out;
                self.nmap.len[c][k] = n as u8;
            }
        }
    }

    // ------------------------------------------------------------ RITUAL

    /// A hand's hold in beats (two phrases).
    fn hold_beats(&self) -> f64 {
        HAND_PHRASES * ritual::PHRASE_BARS * self.meter.len.max(0.5)
    }

    /// The RITUAL target a parameter belongs to (a strip's level, mute and
    /// solo; PULSE's level and mute).
    fn hand_target(id: usize) -> Option<usize> {
        if (MASTER_ROWS..MASTER_ROWS + CHANNELS * CH_STRIDE).contains(&id) {
            let c = (id - MASTER_ROWS) / CH_STRIDE;
            let row = (id - MASTER_ROWS) % CH_STRIDE;
            return matches!(row, C_LEVEL | C_MUTE | C_SOLO).then_some(c);
        }
        (id == P_LEVEL || id == P_MUTE).then_some(PULSE_T)
    }

    /// A hand moved a strip: RITUAL lets it be heard and keeps off it for
    /// a while.
    fn hand_touch(&mut self, id: usize) {
        self.gest_hand(id);
        if !self.rit.active {
            return;
        }
        let Some(i) = Self::hand_target(id) else {
            return;
        };
        let hold = self.hold_beats();
        let quick = self.meter.len.max(0.5) * 0.5;
        let r = &mut *self.rit;
        r.hand[i] = r.clock + hold;
        r.ramps[i].go(1.0, r.clock, quick);
    }

    /// What the patch's scenes offer RITUAL: which are stored, which
    /// channels each lets play and how full it is (its channels' levels,
    /// blended with its place in the patch's order).
    fn ritual_shape(&self) -> Shape {
        let mut sh = Shape::default();
        let mut raw = [0f32; 8];
        for s in 0..SCENE_COUNT {
            if self.scene_word(s, 0) == 0 {
                continue;
            }
            sh.stored |= 1 << s;
            let mut av = 0u8;
            let mut sum = 0.0;
            for c in 0..CHANNELS {
                let km = SCENE_SLOT[ch(c, C_MUTE)] as usize;
                let kl = SCENE_SLOT[ch(c, C_LEVEL)] as usize;
                let mute = f32::from_bits(self.scene_word(s, km));
                let level = f32::from_bits(self.scene_word(s, kl));
                if mute < 0.5 && level.is_finite() && level > -59.9 {
                    av |= 1 << c;
                    sum += db_to_gain(level.min(6.0));
                }
            }
            sh.avail[s] = av;
            raw[s] = sum;
        }
        let n = sh.count();
        let max = raw.iter().cloned().fold(0.0f32, f32::max).max(1e-6);
        let mut rank = 0;
        for s in 0..SCENE_COUNT {
            if sh.stored >> s & 1 == 1 {
                let order = if n > 1 {
                    rank as f32 / (n - 1) as f32
                } else {
                    0.5
                };
                sh.intensity[s] = 0.6 * raw[s] / max + 0.4 * order;
                rank += 1;
            }
        }
        sh
    }

    /// Once a chunk: where RITUAL is in its arc, the decisions of a new
    /// phrase, and its fade gains on the strips and PULSE.
    fn ritual_chunk(&mut self, t: &Transport, beats: f64, bpm: f64, len: usize) {
        let want = self.vals[R_ON] >= 0.5;
        let db = len as f64 * bpm / 60.0 / self.sr as f64;
        let host = !self.standalone;
        let running = if host {
            t.playing && t.beats.is_some()
        } else {
            true
        };
        let bar = self.meter.len.max(0.5);
        let phrase_b = ritual::PHRASE_BARS * bar;
        let was_playing = std::mem::replace(&mut self.rit.was_playing, running);
        if !want || !running {
            if self.rit.active {
                // Off (or the host stopped): everything back in, its
                // notes go (`ritual_voice`).
                self.rit.active = false;
                let clock = self.rit.clock;
                for r in self.rit.ramps.iter_mut() {
                    r.go(1.0, clock, 2.0 * bar);
                }
            }
            if !want {
                self.rit.was_on = false;
                self.rit.k = u64::MAX;
            }
        } else {
            if !self.rit.was_on {
                // Switched on: the arc starts here (the app), or at the
                // song's start when the transport starts with it on, or
                // at this bar when it is switched on while playing.
                self.rit.was_on = true;
                self.rit.ended = false;
                self.rit.k = u64::MAX;
                self.rit.pos = 0.0;
                self.rit.origin = if host && was_playing {
                    (beats / bar).floor() * bar
                } else {
                    0.0
                };
            }
            self.rit.active = true;
            if host {
                if beats < self.rit.origin - 1e-6 {
                    self.rit.origin = 0.0;
                }
                self.rit.pos = beats - self.rit.origin;
            }
            let k = (self.rit.pos / phrase_b + 1e-9).floor().max(0.0) as u64;
            let setup = Setup::from_vals(&self.vals, phrase_b * 60.0 / bpm.max(1.0));
            if k != self.rit.k || self.rit.setup.is_none() {
                let shape = self.ritual_shape();
                let same = self.rit.setup == Some(setup) && shape == self.rit.shape;
                let fresh = self.rit.k == u64::MAX;
                let new = if same && !fresh && k == self.rit.k.wrapping_add(1) {
                    self.rit.next
                } else {
                    ritual::state_at(k, &setup, &shape)
                };
                // A jump in the host: a quick change; otherwise the
                // ritual's own timing.
                let jump = !fresh && k != self.rit.k.wrapping_add(1);
                self.rit.setup = Some(setup);
                self.rit.shape = shape;
                self.ritual_apply(new, &setup, jump, bpm);
                self.rit.k = k;
                self.rit.next = ritual::step(new, k + 1, &setup, &shape);
                self.rit.hushed = false;
                self.ritual_strike(&setup, k);
            } else if self.rit.setup != Some(setup) {
                // A setting moved: the next phrase is worked out again.
                self.rit.setup = Some(setup);
                self.rit.next = ritual::step(self.rit.st, k + 1, &setup, &self.rit.shape);
            }
            self.rit.next_s =
                (((k + 1) as f64 * phrase_b - self.rit.pos) * 60.0 / bpm.max(1.0)) as f32;
            // The end of the arc: on to the next patch, once.
            if setup.end == 2 && setup.u_of(k) >= 1.0 && !self.rit.ended {
                self.rit.ended = true;
                let n = self.bank.as_ref().map(|b| b.patches.len()).unwrap_or(0);
                if self.vals[PATCH] as usize + 1 < n {
                    self.step_patch(1, n);
                    self.rit.ended = false;
                    self.rit.pos = 0.0;
                    self.rit.origin = if host { beats } else { 0.0 };
                    self.rit.k = u64::MAX;
                }
            }
            if !host {
                self.rit.pos += db;
            }
        }
        // REGISTER: RITUAL's sink, from where the phrase is in the arc.
        self.reg.sink = match (self.rit.active, self.rit.setup) {
            (true, Some(setup)) if self.rit.k != u64::MAX => crate::register::sink_steps(
                R_SINK_STEPS[(self.vals[R_SINK] as usize).min(R_SINK_STEPS.len() - 1)],
                self.vals[R_SINK_ARCS] >= 0.5,
                setup.arc,
                setup.u_of(self.rit.k),
            ),
            _ => 0,
        };
        // The fade gains over this chunk.
        let c0 = self.rit.clock;
        let c1 = c0 + db;
        self.rit.clock = c1;
        let active = self.active;
        for c in 0..CHANNELS {
            let r = self.rit.ramps[c];
            self.cores[active][c].ext = [r.at(c0), r.at(c1)];
        }
        let r = self.rit.ramps[PULSE_T];
        self.pulse.ext = [r.at(c0), r.at(c1)];
    }

    /// Carry out a phrase's state: the scene, the fades, the harmony.
    fn ritual_apply(&mut self, new: RState, setup: &Setup, jump: bool, bpm: f64) {
        let _ = bpm;
        let bar = self.meter.len.max(0.5);
        let clock = self.rit.clock;
        // The scene: unless a hand chose one a moment ago.
        let scene = new.scene as usize;
        if clock >= self.rit.hand_scene
            && self.vals[SCENE] as usize != scene
            && self.scene_word(scene, 0) != 0
        {
            let beats = if jump {
                bar
            } else {
                ritual::morph_bars(setup.activity) * bar
            };
            self.rit.acting = true;
            self.morph_override = Some(beats);
            self.perform(SCENE, scene as f32);
            self.scene_change(scene, 0.0);
            self.morph_override = None;
            self.rit.acting = false;
        }
        let fade = if jump {
            0.25 * bar
        } else {
            ritual::fade_bars(setup.activity) * bar
        };
        for i in 0..TARGETS {
            let on = new.on >> i & 1 == 1 || clock < self.rit.hand[i];
            self.rit.ramps[i].go(if on { 1.0 } else { 0.0 }, clock, fade);
        }
        self.rit.st = new;
    }

    /// One-shot channels: RITUAL strikes their notes again on some phrase
    /// lines.
    fn ritual_strike(&mut self, setup: &Setup, k: u64) {
        for c in 0..CHANNELS {
            if self.vals[ch(c, C_PLAY)] as usize != 2 || self.rit.nnotes[c] == 0 {
                continue;
            }
            let p = (harmony::hash(setup.seed ^ 0x5157, k * 8 + c as u64) >> 8) as f32
                / (1u32 << 24) as f32;
            if p < 0.3 + 0.5 * setup.activity {
                let o = self.rit.notes[c][0];
                self.push_ev(c, 0, Ev::On(o, RIT_VEL));
            }
        }
    }

    /// The notes RITUAL holds on channel `c` (Root or Chord): the key's
    /// root (moved by the drift) near the channel's middle, in its key
    /// range, as heard after its Pitch.
    fn ritual_notes(&self, c: usize, rule: &KeyRule, out: &mut [u8; MAX_MAP]) -> usize {
        let play = self.vals[R_PLAY] as usize;
        if play == 0 {
            return 0;
        }
        let lo = self.vals[ch(c, C_KEY_LO)] as i32;
        let hi = self.vals[ch(c, C_KEY_HI)] as i32;
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        let pitch = self.pitch_of(c);
        // Heard notes around the channel's middle, in a low register.
        let mid = ((lo + hi) / 2 + pitch).clamp(38, 55);
        let sc = rule.scale;
        let root = (mid - sc.root as i32).div_euclid(12) * 12 + sc.root as i32;
        let root = if mid - root > 6 { root + 12 } else { root };
        let d0 = sc.degree(root) + rule.shift as i32 + rule.reg_steps as i32;
        let steps: &[i32] = match (play, rule.chord) {
            (1, _) => &[0],
            (_, 1) => &[0, 4],
            (_, 2) => &[0, 2, 4],
            (_, 3) => &[0, 3, 4],
            (_, 4) => &[0, 2, 4, 6],
            (_, 5) => &[0, 1, 2],
            (_, 7) => &[-7, 0, 4],
            _ => &[0, 4, 9],
        };
        let mut n = 0;
        for st in steps {
            let k = sc.note(d0 + st) - pitch;
            let k = if k < lo && k + 12 <= hi {
                k + 12
            } else if k > hi && k - 12 >= lo {
                k - 12
            } else {
                k
            };
            if !(lo..=hi).contains(&k) {
                continue;
            }
            // REGISTER: the register's semitones and the fold, as heard.
            let k = rule.place(k + pitch) - pitch;
            if (0..=127).contains(&k) && !out[..n].contains(&(k as u8)) {
                out[n] = k as u8;
                n += 1;
            }
        }
        n
    }

    /// Once a chunk: the notes RITUAL holds follow its state (on, the
    /// patch, the key, the drift, Play).
    fn ritual_voice(&mut self, _t: &Transport, _beats: f64, _bpm: f64) {
        let on = self.rit.active && !self.rit.hushed && self.vals[R_PLAY] as usize > 0;
        // The rule its own notes use: the key's root and mode even with
        // KEY off (the player's keys stay free then).
        let rule = self.key_rule_on(1);
        let mut sig = harmony::hash(on as u32, self.vals[R_PLAY] as u64) as u64;
        sig ^= (harmony::hash(
            rule.reg_semis as u8 as u32 | (rule.reg_steps as u8 as u32) << 8,
            rule.floor as u64 | (rule.ceil as u64) << 8,
        ) as u64)
            << 21;
        sig = sig << 1
            ^ harmony::hash(
                rule.scale.root as u32 | (rule.scale.mode as u32) << 8 | (rule.chord as u32) << 16,
                (rule.shift as i64 + 64) as u64,
            ) as u64;
        for c in 0..CHANNELS {
            let w = self.vals[ch(c, C_KEY_LO)] as u64
                | (self.vals[ch(c, C_KEY_HI)] as u64) << 8
                | (self.vals[ch(c, C_PITCH)] as u64) << 16;
            sig = sig.rotate_left(7) ^ harmony::hash(c as u32, w) as u64;
        }
        let sig = sig | 1;
        if sig == self.rit.voiced {
            return;
        }
        self.rit.voiced = sig;
        for c in 0..CHANNELS {
            let mut want = [0u8; MAX_MAP];
            let n = if on {
                self.ritual_notes(c, &rule, &mut want)
            } else {
                0
            };
            let had_n = self.rit.nnotes[c] as usize;
            let had = self.rit.notes[c];
            for &o in &want[..n] {
                if !had[..had_n].contains(&o) {
                    self.note_up(c, 0, o, RIT_VEL);
                }
            }
            for &o in &had[..had_n] {
                if !want[..n].contains(&o) {
                    self.note_down(c, 0, o);
                }
            }
            self.rit.notes[c] = want;
            self.rit.nnotes[c] = n as u8;
        }
    }

    pub fn panic(&mut self) {
        self.pulse.all_off();
        self.loops_stop();
        self.down = [false; 128];
        self.note_src = [[0; 128]; CHANNELS];
        self.nmap.clear();
        self.rit.nnotes = [0; CHANNELS];
        self.rit.voiced = 0;
        self.rit.hushed = true;
        self.trig_on = [false; CHANNELS];
        for c in 0..CHANNELS {
            self.push_ev(c, 0, Ev::AllOff);
        }
        for c in self.cores[1 - self.active].iter_mut() {
            c.release_all();
        }
    }

    /// All notes off (CC 123): every note of every channel (keys, latched
    /// and sustained notes, RITUAL's, the old patch's tail) gets its
    /// note-off at `at` and ends with its normal release; the effect tails
    /// ring on and PULSE hits already sounding play out. The loopers stop
    /// as in a panic (a host sends All Notes Off when its transport stops,
    /// and a looper would otherwise play on for ever). Unlike `panic`, no
    /// engine is stopped.
    pub fn notes_off(&mut self, at: u32) {
        self.loops_stop();
        self.down = [false; 128];
        self.note_src = [[0; 128]; CHANNELS];
        self.nmap.clear();
        self.rit.nnotes = [0; CHANNELS];
        self.rit.voiced = 0;
        self.rit.hushed = true;
        self.trig_on = [false; CHANNELS];
        for c in 0..CHANNELS {
            self.push_ev(c, at, Ev::NotesOff);
        }
        for c in self.cores[1 - self.active].iter_mut() {
            c.release_all();
        }
    }

    /// All sound off (CC 120): the notes end as in a panic, and the whole
    /// output fades to silence in `HUSH_S`; then every channel (both
    /// cores), PULSE and the master's delay, reverb, shimmer, freeze and
    /// Space start afresh, so no tail rings on. Click free.
    pub fn sound_off(&mut self) {
        self.panic();
        self.hush = ((HUSH_S * self.sr) as u32).max(1);
    }

    /// The fade of `sound_off` over one chunk of the output (main and
    /// aux), and the flush when it reaches silence.
    fn hush_chunk(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [(&mut [f32], &mut [f32])],
        pos: usize,
    ) {
        let total = ((HUSH_S * self.sr) as u32).max(1) as f32;
        let len = l.len().min(r.len());
        for i in 0..len {
            let left = self.hush.saturating_sub(i as u32 + 1) as f32;
            let g = left / total;
            l[i] *= g;
            r[i] *= g;
            for (al, ar) in aux.iter_mut() {
                al[pos + i] *= g;
                ar[pos + i] *= g;
            }
        }
        self.hush = self.hush.saturating_sub(len as u32);
        if self.hush == 0 {
            let seed = self.seed();
            for core in self.cores.iter_mut() {
                for c in core.iter_mut() {
                    c.reset(seed);
                }
            }
            self.tail = false;
            self.master.reset();
            self.pulse.flush();
        }
    }

    fn push_ev(&mut self, c: usize, at: u32, e: Ev) {
        if self.nev[c] < MAX_EV {
            self.ev[c][self.nev[c]] = (at, e);
            self.nev[c] += 1;
        }
    }

    /// Whether target `t` (a channel, or `ROUTE_GLOBAL`) listens to MIDI
    /// channel `chan` (the routing words; 0 is the MIDI Channel filter).
    fn chan_ok(&self, t: usize, chan: u8) -> bool {
        let w = self.shared.data_get(ROUTE_BASE + t);
        if w == 0 {
            let want = self.vals[MIDI_CH] as usize;
            return want == 0 || chan as usize == want - 1;
        }
        w & ROUTE_ANY != 0 || w & (1 << (chan & 15)) != 0
    }

    /// One MIDI event at `at` samples into the chunk, from source `src`
    /// (see `routed`) allowed to reach the targets in `mask`.
    fn midi(&mut self, at: u32, n: &Note, bpm: f64, mask: u32, src: u16) {
        let chan = n.channel;
        let editor = src == SRC_EDITOR;
        let ok: [bool; ROUTE_TARGETS] =
            std::array::from_fn(|t| mask >> t & 1 == 1 && (editor || self.chan_ok(t, chan)));
        if !editor && self.learn_trigger(n) {
            return;
        }
        if !editor && self.triggers(at, n, mask) {
            return;
        }
        let zone = (self.vals[KS_ZONE] as usize).min(KS_ROOTS.len() - 1);
        let root = KS_ROOTS[zone] as usize;
        let global = ok[ROUTE_GLOBAL];
        match n.kind {
            NoteKind::On { key, velocity } => {
                self.notes_seen = self.notes_seen.wrapping_add(1);
                let k = key as usize;
                if zone > 0 && k >= root && k < root + KS_KEYS {
                    if global {
                        self.keyswitch(k - root, bpm);
                    }
                    return;
                }
                // PULSE's eight keys play its voices.
                if let Some(proot) = self.pulse_root() {
                    if k >= proot && k < proot + PULSE_VOICES {
                        if ok[ROUTE_PULSE] {
                            self.pulse.play(at, k - proot, velocity);
                        }
                        return;
                    }
                }
                if !ok[..CHANNELS].iter().any(|o| *o) {
                    return;
                }
                if !self.any_sound && self.idle() {
                    // A note out of silence: the evolution starts from the
                    // top, as in a fresh instance (a bounce repeats).
                    let seed = self.seed();
                    for c in self.cores[self.active].iter_mut() {
                        c.restart_life(seed);
                    }
                }
                self.down[k] = true;
                self.down_vel[k] = velocity;
                for c in 0..CHANNELS {
                    let lo = self.vals[ch(c, C_KEY_LO)] as u8;
                    let hi = self.vals[ch(c, C_KEY_HI)] as u8;
                    if ok[c] && key >= lo.min(hi) && key <= hi.max(lo) {
                        let was = self.note_src[c][k];
                        self.note_src[c][k] = src;
                        if was == 0 {
                            self.key_on(c, at, key, velocity);
                        } else {
                            // Held already. Another source: it starts
                            // again, now owned by this source; the same
                            // source again: struck again.
                            let n = self.nmap.len[c][k] as usize;
                            let notes = self.nmap.map[c][k];
                            for &o in &notes[..n] {
                                if was != src && self.nmap.count[c][o as usize] <= 1 {
                                    self.push_ev(c, at, Ev::Off(o));
                                }
                                self.push_ev(c, at, Ev::On(o, velocity));
                            }
                        }
                    }
                }
            }
            NoteKind::Off { key, .. } | NoteKind::Choke { key } => {
                let k = key as usize;
                if zone > 0 && k >= root && k < root + KS_KEYS {
                    return;
                }
                if let Some(proot) = self.pulse_root() {
                    if k >= proot && k < proot + PULSE_VOICES {
                        return;
                    }
                }
                // The off goes where this source's on went, whatever the
                // routing says now (a routing changed while a key is held
                // leaves nothing stuck).
                for c in 0..CHANNELS {
                    if self.note_src[c][k] == src {
                        self.note_src[c][k] = 0;
                        self.key_off(c, at, key);
                    }
                }
                self.down[k] = (0..CHANNELS).any(|c| self.note_src[c][k] != 0);
            }
            NoteKind::Bend(b) => self.send_to(&ok, at, Ev::Bend(b)),
            NoteKind::Pressure(p) => self.send_to(&ok, at, Ev::Pressure(p)),
            NoteKind::PolyPressure { value, .. } => self.send_to(&ok, at, Ev::Pressure(value)),
            NoteKind::AllOff { sound } => {
                if global {
                    if sound {
                        self.sound_off();
                    } else {
                        self.notes_off(at);
                    }
                }
            }
            NoteKind::Program(p) if global => match self.vals[PC_MODE] as usize {
                1 => {
                    let len = self.bank.as_ref().map(|b| b.patches.len()).unwrap_or(0);
                    if (p as usize) < len {
                        self.perform(PATCH, p as f32);
                        self.patch_seen = p as usize;
                        self.patch_change(p as usize);
                    }
                }
                2 => {
                    let s = p as usize % 8;
                    self.perform(SCENE, s as f32);
                    self.scene_change(s, bpm);
                }
                _ => {}
            },
            NoteKind::Program(_) => {}
            NoteKind::Cc(num, v) => self.cc(at, num, v, bpm, &ok),
        }
    }

    /// The first of PULSE's eight live keys (None: PULSE Notes off).
    fn pulse_root(&self) -> Option<usize> {
        let i = self.vals[P_NOTES] as usize;
        (i > 0).then(|| NOTE_ROOT_KEYS[i.min(NOTE_ROOT_KEYS.len() - 1)] as usize)
    }

    fn send_to(&mut self, ok: &[bool; ROUTE_TARGETS], at: u32, e: Ev) {
        for (c, _) in ok.iter().enumerate().take(CHANNELS).filter(|(_, o)| **o) {
            self.push_ev(c, at, e);
        }
    }

    /// The editor waits for a trigger for a channel: this event becomes it.
    fn learn_trigger(&mut self, n: &Note) -> bool {
        let want = self.shared.scope[scope::LEARN_TRIG].get() as usize;
        if want == 0 || want > TRIG_COUNT {
            return false;
        }
        let c = want - 1;
        let w = match n.kind {
            NoteKind::Cc(num, v) if v > 0.0 && num != 120 && num != 123 => {
                trigger_word(TRIG_CC, num, Some(n.channel), 64)
            }
            NoteKind::On { key, .. } => trigger_word(TRIG_NOTE, key, Some(n.channel), 1),
            NoteKind::Program(p) => trigger_word(TRIG_PROGRAM, p, Some(n.channel), 0),
            _ => return false,
        };
        self.shared.data_set(TRIG_BASE + c * TRIG_WORDS, w);
        if self.shared.data_get(TRIG_BASE + c * TRIG_WORDS + 1) == 0 {
            // C4 at velocity 100, played while held.
            self.shared
                .data_set(TRIG_BASE + c * TRIG_WORDS + 1, 100 << 8 | 60);
        }
        self.shared.scope[scope::LEARN_TRIG].set(0.0);
        // A learned trigger is saved data the host cannot see (lock-free).
        self.shared.mark_dirty_rt();
        self.trig_last[c] = 1.0;
        true
    }

    /// Fire the triggers this event matches; true when it was one.
    fn triggers(&mut self, at: u32, n: &Note, mask: u32) -> bool {
        let mut hit = false;
        for c in 0..TRIG_COUNT {
            let w = self.shared.data_get(TRIG_BASE + c * TRIG_WORDS);
            if w >> 31 == 0 {
                continue;
            }
            // From a device routed to the channel (or PULSE) or to the
            // global controls.
            let target = c.min(ROUTE_PULSE);
            if mask >> target & 1 == 0 && mask >> ROUTE_GLOBAL & 1 == 0 {
                continue;
            }
            let want_ch = (w >> 8) & 0x1f;
            if want_ch != 0 && want_ch != n.channel as u32 + 1 {
                continue;
            }
            let kind = (w >> 28) & 7;
            let num = ((w >> 16) & 0x7f) as u8;
            let th = (w & 0x7f) as f32 / 127.0;
            let press = match (kind, n.kind) {
                (TRIG_CC, NoteKind::Cc(k, v)) if k == num => {
                    let last = self.trig_last[c];
                    self.trig_last[c] = v;
                    let th = th.max(1.0 / 127.0);
                    if v >= th && last < th {
                        Some(true)
                    } else if v < th && last >= th {
                        Some(false)
                    } else {
                        // Moving on the same side: still the trigger's.
                        hit = true;
                        None
                    }
                }
                (TRIG_NOTE, NoteKind::On { key, .. }) if key == num => Some(true),
                (TRIG_NOTE, NoteKind::Off { key, .. }) if key == num => Some(false),
                (TRIG_PROGRAM, NoteKind::Program(p)) if p == num => Some(true),
                _ => None,
            };
            let Some(press) = press else {
                continue;
            };
            hit = true;
            if c >= CHANNELS {
                // PULSE: a press starts or stops it, or asks for a fill.
                if press {
                    if c == TRIG_PULSE_RUN {
                        let v = if self.vals[P_RUN] >= 0.5 { 0.0 } else { 1.0 };
                        self.perform(P_RUN, v);
                    } else {
                        self.pulse.fill_ask = true;
                    }
                }
                continue;
            }
            let w1 = self.shared.data_get(TRIG_BASE + c * TRIG_WORDS + 1);
            let key = (w1 & 0x7f) as u8;
            let vel = ((w1 >> 8) & 0x7f).max(1) as f32 / 127.0;
            let toggle = w1 >> 16 & 1 == 1 || kind == TRIG_PROGRAM;
            if press {
                if self.trig_on[c] {
                    self.push_ev(c, at, Ev::Off(key));
                    self.trig_on[c] = false;
                    if toggle {
                        continue;
                    }
                }
                self.push_ev(c, at, Ev::On(key, vel));
                self.trig_on[c] = true;
            } else if !toggle && self.trig_on[c] {
                self.push_ev(c, at, Ev::Off(key));
                self.trig_on[c] = false;
            }
        }
        hit
    }

    fn cc(&mut self, at: u32, num: u8, v: f32, bpm: f64, ok: &[bool; ROUTE_TARGETS]) {
        let global = ok[ROUTE_GLOBAL];
        // All sound off (a hard stop of voices and tails), all notes off
        // (note-offs with the normal release, tails ring).
        if num == 120 || num == 123 {
            if global {
                if num == 120 {
                    self.sound_off();
                } else {
                    self.notes_off(at);
                }
            }
            return;
        }
        let prev = self.last_cc[num as usize];
        self.last_cc[num as usize] = v;
        self.shared.scope[scope::LAST_CC].set(num as f32 + 1.0);
        // MIDI learn: the editor named a target, the next controller takes it.
        let learn = self.shared.scope[scope::LEARN].get() as u32;
        // The sustain pedal can be learned for a looper or a gesture (it
        // then no longer holds notes).
        let action = |t: u32| (memory::LEARN_GEST..=memory::LEARN_LOOP_CLEAR + 5).contains(&t);
        if learn > 0 && (num != 64 || action(learn - 1)) && global {
            let target = learn - 1;
            let base = LEARN_BASE;
            // The slot of this controller or this target, else a free one.
            let word = |k: usize| self.shared.data_get(base + k);
            let slot = (0..LEARN_SLOTS)
                .find(|&k| {
                    let w = word(k);
                    w != 0 && ((w >> 16) == num as u32 + 1 || (w & 0xffff) == target)
                })
                .or_else(|| (0..LEARN_SLOTS).find(|&k| word(k) == 0));
            if let Some(k) = slot {
                self.shared
                    .data_set(base + k, ((num as u32 + 1) << 16) | (target & 0xffff));
                self.shared.mark_dirty_rt();
            }
            self.shared.scope[scope::LEARN].set(0.0);
            return;
        }
        let pedal_learned = num == 64
            && (0..LEARN_SLOTS).any(|k| {
                let w = self.shared.data_get(LEARN_BASE + k);
                w >> 16 == 65 && action(w & 0xffff)
            });
        match num {
            1 => self.send_to(ok, at, Ev::Wheel(v)),
            64 if !pedal_learned => self.send_to(ok, at, Ev::Sustain(v >= 0.5)),
            _ => {}
        }
        if !global {
            return;
        }
        for k in 0..LEARN_SLOTS {
            let w = self.shared.data_get(LEARN_BASE + k);
            if w == 0 || (w >> 16) != num as u32 + 1 {
                continue;
            }
            let target = w & 0xffff;
            let rising = v >= 0.5 && prev < 0.5;
            let bank_len = self.bank.as_ref().map(|b| b.patches.len()).unwrap_or(0);
            match target {
                LEARN_PATCH_NEXT if rising => self.step_patch(1, bank_len),
                LEARN_PATCH_BACK if rising => self.step_patch(-1, bank_len),
                LEARN_SCENE_NEXT | LEARN_SCENE_BACK if rising => {
                    let s = self.vals[SCENE] as usize;
                    let n = if target == LEARN_SCENE_NEXT {
                        (s + 1) % 8
                    } else {
                        (s + 7) % 8
                    };
                    self.perform(SCENE, n as f32);
                    self.scene_change(n, bpm);
                }
                LEARN_PANIC if rising => self.panic(),
                t @ memory::LEARN_LOOP..=0xffe5 if rising => {
                    self.loop_press((t - memory::LEARN_LOOP) as usize)
                }
                t @ memory::LEARN_LOOP_CLEAR..=0xffed if rising => self.perform(
                    lp((t - memory::LEARN_LOOP_CLEAR) as usize, LP_STATE),
                    crate::looper::L_EMPTY as f32,
                ),
                t @ memory::LEARN_GEST..=0xffd3 if rising => {
                    let beats = self.mem.beats;
                    self.gest_cmd(
                        (t - memory::LEARN_GEST) as usize,
                        crate::descent::G_PRESS,
                        beats,
                    )
                }
                t if (t as usize) < COUNT => {
                    let id = t as usize;
                    let p = &PARAMS[id];
                    self.leave_morph(id);
                    self.perform(id, p.from_normalized(v));
                    self.scene2_take(id);
                    self.hand_touch(id);
                    if id == SCENE {
                        let s = self.vals[SCENE] as usize;
                        self.scene_change(s, bpm);
                    } else if id == PATCH {
                        let p = self.vals[PATCH] as usize;
                        self.patch_seen = p;
                        self.patch_change(p);
                    }
                }
                _ => {}
            }
        }
    }

    /// Render a block: `l`, `r` the main output, `aux` the channels' own.
    pub fn process(
        &mut self,
        values: &[f32],
        t: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [(&mut [f32], &mut [f32])],
    ) {
        if t.offline {
            self.wait_offline();
        }
        self.take_inbox(t.offline);
        self.morph_release_taken(values);
        // Take the host's values, except where a morph or a keyswitch has
        // just set one (it reaches the host after this block).
        let mut moved = 0;
        let mut touched = [0u16; 8];
        let mut nt = 0;
        for i in 0..COUNT {
            if (values[i] - self.seen[i]).abs() > 1e-6 {
                self.seen[i] = values[i];
                // Not the engine's own value coming back from the host.
                let theirs = (values[i] - self.vals[i]).abs() > 1e-5;
                if theirs {
                    moved += 1;
                }
                self.vals[i] = values[i];
                if theirs {
                    self.scene2_take(i);
                    // A hand's move: RITUAL's strips and the gestures.
                    if nt < touched.len() {
                        touched[nt] = i as u16;
                        nt += 1;
                    }
                }
            }
        }
        if moved <= BULK {
            for id in touched[..nt].iter() {
                self.hand_touch(*id as usize);
            }
        }
        // Many values at once (a restored state, a host setting every
        // parameter): they already are the sound, so a patch or scene that
        // moved with them is taken as it is, not loaded over them.
        if moved > BULK {
            self.patch_seen = self.vals[PATCH] as usize;
            self.scene_seen = self.vals[SCENE] as usize;
            self.scene2_base_all();
            let b = self.free_beats;
            self.gest_patch(b);
        }
        let bpm = if t.tempo > 1.0 {
            t.tempo
        } else {
            self.vals[TEMPO].clamp(30.0, 300.0) as f64
        };
        // The bar grid: the host's time signature and bar start, else 4/4
        // from the song's start (the app sends its own setting).
        self.tsig = match t.tsig {
            Some(ts) if (1..=64).contains(&ts.0) && matches!(ts.1, 1 | 2 | 4 | 8 | 16 | 32) => ts,
            _ => (4, 4),
        };
        let bar_len = t.bar_beats();
        self.meter = Meter {
            len: bar_len,
            origin: match (t.bar_start, t.beats) {
                (Some(b), Some(_)) if t.playing && b.is_finite() => b.rem_euclid(bar_len),
                _ => 0.0,
            },
        };
        // The first block takes the patch and scene as they are (a restored
        // project or session keeps its own values).
        if self.patch_seen == usize::MAX {
            self.patch_seen = self.vals[PATCH] as usize;
            self.scene_seen = self.vals[SCENE] as usize;
            self.scene2_base_all();
            let b = self.free_beats;
            self.gest_patch(b);
        }
        // Patch and scene parameters moved by the host or the editor.
        let p = self.vals[PATCH] as usize;
        if p != self.patch_seen {
            self.patch_seen = p;
            self.patch_change(p);
        }
        let s = self.vals[SCENE] as usize;
        if s != self.scene_seen {
            self.scene_change(s, bpm);
        }
        self.seed_now = self.seed();
        self.loops_block(bpm);
        self.loops_snap();
        self.desc_block();
        // REGISTER (0.23): with no key held, the rule is taken as it is
        // now, so a note in this block plays it at once (rather than its
        // old note moved a chunk later).
        if self.note_src.iter().all(|c| c.iter().all(|k| *k == 0)) {
            self.rule = self.key_rule();
        }
        let n = l.len().min(r.len());
        let mut ni = 0;
        let mut pos = 0;
        self.bar_in_block = None;
        while pos < n {
            // Chunks end on multiples of CHUNK counted from the start.
            let into = (self.counter % CHUNK as u64) as usize;
            let len = (CHUNK - into).min(n - pos);
            self.nev = [0; CHANNELS];
            if self.panic_pending {
                self.panic_pending = false;
                self.panic();
            }
            if self.retrigger {
                self.retrigger = false;
                // The keys still held play on in the new patch, on the
                // channels they were playing (where its key ranges allow).
                for k in 0..128u8 {
                    let vel = self.down_vel[k as usize];
                    for c in 0..CHANNELS {
                        if self.note_src[c][k as usize] == 0 {
                            continue;
                        }
                        let lo = self.vals[ch(c, C_KEY_LO)] as u8;
                        let hi = self.vals[ch(c, C_KEY_HI)] as u8;
                        if k >= lo.min(hi) && k <= hi.max(lo) {
                            self.rule = self.key_rule();
                            self.key_on(c, 0, k, vel);
                        } else {
                            self.note_src[c][k as usize] = 0;
                        }
                    }
                }
            }
            if pos == 0 && self.shared.scope.len() >= scope::END {
                // PULSE from the editor: a fill, a voice played.
                let sc = &self.shared.scope;
                if sc[scope::PULSE_FILL].get() > 0.5 {
                    sc[scope::PULSE_FILL].set(0.0);
                    self.pulse.fill_ask = true;
                }
                let pv = sc[scope::PULSE_PLAY].get() as usize;
                if pv > 0 {
                    let vel = sc[scope::PULSE_PLAY_VEL].get();
                    sc[scope::PULSE_PLAY].set(0.0);
                    self.pulse.play(0, pv - 1, vel.max(0.05));
                }
                // Voices played in the editor, every click (a queue).
                while let Some((_, v, vel)) = self.hand.pulse_play.pop() {
                    if v != 0xff {
                        self.pulse.play(0, v as usize, vel.max(0.05));
                    }
                }
            }
            if pos == 0 {
                // Notes played in the editor, at the block's start.
                while let Some((on, key, vel)) = self.hand.notes.pop() {
                    if key == 0xff {
                        self.panic();
                        continue;
                    }
                    let kind = if on {
                        NoteKind::On {
                            key,
                            velocity: vel.max(0.01),
                        }
                    } else {
                        NoteKind::Off { key, velocity: 0.0 }
                    };
                    let nt = Note {
                        offset: 0,
                        kind,
                        channel: 0,
                    };
                    self.midi(0, &nt, bpm, TARGET_ALL, SRC_EDITOR);
                }
            }
            while ni < notes.len() && (notes[ni].offset as usize) < pos + len {
                let at = (notes[ni].offset as usize).saturating_sub(pos) as u32;
                let nt = notes[ni];
                let (mask, src) = self.route_of(ni, &nt);
                self.midi(at, &nt, bpm, mask, src);
                ni += 1;
            }
            let beats = match t.beats {
                Some(b) if t.playing => b + pos as f64 * bpm / 60.0 / self.sr as f64,
                _ => self.free_beats,
            };
            self.last_beats = beats;
            // A bar starting in this chunk: where (samples in), if any.
            let spb = 60.0 / bpm * self.sr as f64;
            let bar_at = {
                let m = self.meter;
                let next = m.origin + ((beats - m.origin) / m.len - 1e-9).ceil() * m.len;
                let off = ((next - beats) * spb).round();
                (off >= 0.0 && off < len as f64).then_some(off as usize)
            };
            if let (None, Some(o)) = (self.bar_in_block, bar_at) {
                self.bar_in_block = Some(pos + o);
            }
            if let Some(o) = bar_at {
                for c in 0..CHANNELS {
                    if std::mem::take(&mut self.loop_start[c]) {
                        // Latched: the key goes up again at once.
                        let k = crate::sampler::ROOT as u8;
                        self.push_ev(c, o as u32, Ev::On(k, 1.0));
                        self.push_ev(c, o as u32, Ev::Off(k));
                    }
                }
            }
            self.ritual_chunk(t, beats, bpm, len);
            self.key_chunk(beats);
            self.ritual_voice(t, beats, bpm);
            self.mem.bar_at = bar_at;
            self.gest_chunk(beats, bar_at, bpm);
            self.input(&l[pos..pos + len], &r[pos..pos + len]);
            self.desc_on(len);
            self.render_chunk(
                t,
                beats,
                bpm,
                len,
                &mut l[pos..pos + len],
                &mut r[pos..pos + len],
                aux,
                pos,
            );
            self.desc_off();
            if self.hush > 0 {
                self.hush_chunk(&mut l[pos..pos + len], &mut r[pos..pos + len], aux, pos);
            }
            self.record(bar_at, &l[pos..pos + len], &r[pos..pos + len]);
            let db = len as f64 * bpm / 60.0 / self.sr as f64;
            self.free_beats += db;
            self.morph_step(db);
            self.counter += len as u64;
            pos += len;
        }
        while ni < notes.len() {
            let nt = notes[ni];
            let (mask, src) = self.route_of(ni, &nt);
            self.midi(0, &nt, bpm, mask, src);
            ni += 1;
        }
        self.nrouted = 0;
        self.publish(bpm);
        self.memory_publish();
    }

    /// Waiting for audio: a Resample armed or recording, or a channel
    /// playing the input.
    pub fn listening(&self) -> bool {
        self.pulse.running()
            || self.rec.is_some()
            || self.rec_back.is_some()
            || self.loops_live()
            || (0..CHANNELS).any(|c| self.vals[ch(c, C_SOURCE)] as usize == SRC_INPUT)
    }

    /// The targets and source of note `i` of this block.
    fn route_of(&self, i: usize, n: &Note) -> (u32, u16) {
        if i < self.nrouted {
            let w = self.routed[i];
            (
                w & 0xff,
                (((w >> 8) & 0xff) as u16) << 4 | n.channel as u16 | 0x1000,
            )
        } else {
            (TARGET_ALL, n.channel as u16 + 1)
        }
    }

    /// The audio input of a chunk through Input Gain and the gate.
    fn input(&mut self, l: &[f32], r: &[f32]) {
        let n = l.len().min(CHUNK);
        let g = db_to_gain(self.vals[IN_GAIN]);
        let gate_db = self.vals[IN_GATE];
        let gate_on = gate_db > -79.9;
        let open_th = db_to_gain(gate_db);
        let close_th = open_th * 0.7;
        let sr = self.sr;
        let env_rel = (-1.0 / (0.05 * sr)).exp();
        let up = 1.0 - (-1.0 / (0.001 * sr)).exp();
        let down = 1.0 - (-1.0 / (0.08 * sr)).exp();
        let mut pk = self.in_peak * (-(n as f32) / (0.3 * sr)).exp();
        for i in 0..n {
            let (a, b) = (l[i] * g, r[i] * g);
            let a = if a.is_finite() { a } else { 0.0 };
            let b = if b.is_finite() { b } else { 0.0 };
            let x = a.abs().max(b.abs());
            pk = pk.max(x);
            self.gate_env = x.max(self.gate_env * env_rel);
            // Hysteresis: opens above the threshold, closes 3 dB below.
            let open = !gate_on
                || self.gate_env > open_th
                || (self.gate_env >= close_th && self.gate_gain > 0.5);
            let want = if open { 1.0 } else { 0.0 };
            let k = if want > self.gate_gain { up } else { down };
            self.gate_gain += (want - self.gate_gain) * k;
            self.in_l[i] = a * self.gate_gain;
            self.in_r[i] = b * self.gate_gain;
        }
        self.in_peak = pk;
    }

    /// Resample: wait for a bar, then copy the chosen source into the
    /// buffer until it holds the bars asked for; hand it back.
    fn record(&mut self, bar_at: Option<usize>, out_l: &[f32], out_r: &[f32]) {
        let st = self.shared.scope[scope::RS_STATE].get();
        if st == live::RS_CANCEL {
            if let Some(mut b) = self.rec.take() {
                b.used = 0;
                self.rec_back = Some(b);
                self.hand.pending.store(true, Ordering::Release);
            }
            self.recording = false;
            self.shared.scope[scope::RS_STATE].set(live::RS_IDLE);
            return;
        }
        let Some(buf) = self.rec.as_mut() else {
            return;
        };
        let n = out_l.len().min(CHUNK);
        let from = if self.recording {
            0
        } else if buf.now {
            // A field recording (0.23) starts at once.
            self.recording = true;
            buf.used = 0;
            self.shared.scope[scope::RS_STATE].set(live::RS_RECORDING);
            0
        } else {
            match bar_at {
                Some(o) => {
                    self.recording = true;
                    buf.used = 0;
                    self.shared.scope[scope::RS_STATE].set(live::RS_RECORDING);
                    o
                }
                None => return,
            }
        };
        let src = buf
            .src
            .unwrap_or(self.vals[RS_SOURCE] as usize)
            .min(RS_SOURCES.len() - 1);
        for i in from..n {
            if buf.used >= buf.want || buf.used >= buf.l.len() {
                break;
            }
            let (a, b) = match src {
                6 => (out_l[i], out_r[i]),
                7 => (self.in_l[i], self.in_r[i]),
                c => {
                    let chn = &self.cores[self.active][c];
                    (chn.tap_l[i], chn.tap_r[i])
                }
            };
            buf.l[buf.used] = a;
            buf.r[buf.used] = b;
            buf.used += 1;
        }
        self.shared.scope[scope::RS_PROGRESS].set(buf.used as f32 / buf.want.max(1) as f32);
        if buf.used >= buf.want || buf.used >= buf.l.len() {
            self.rec_back = self.rec.take();
            self.recording = false;
            self.shared.scope[scope::RS_STATE].set(live::RS_SAVING);
            self.hand.pending.store(true, Ordering::Release);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_chunk(
        &mut self,
        t: &Transport,
        beats: f64,
        bpm: f64,
        len: usize,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [(&mut [f32], &mut [f32])],
        pos: usize,
    ) {
        for b in [&mut self.main, &mut self.sa, &mut self.sb] {
            b[0][..len].fill(0.0);
            b[1][..len].fill(0.0);
        }
        let any_solo = (0..CHANNELS).any(|c| self.vals[ch(c, C_SOLO)] > 0.5);
        let cx = ChCtx {
            transport: t,
            beats,
            bpm,
            seed: self.seed_now,
            any_solo,
            darkness: self.vals[DARKNESS] * 0.01,
            fade: 1.0,
            input: (&self.in_l[..len], &self.in_r[..len]),
        };
        let [ml, mr] = &mut self.main;
        let [al, ar] = &mut self.sa;
        let [bl, br] = &mut self.sb;
        let mut sound = false;
        let core = &mut self.cores[self.active];
        for (c, chn) in core.iter_mut().enumerate() {
            chn.process(
                &self.vals,
                &self.ev[c][..self.nev[c]],
                &cx,
                (&mut ml[..len], &mut mr[..len]),
                (&mut al[..len], &mut ar[..len]),
                (&mut bl[..len], &mut br[..len]),
            );
            self.own[c][0][..len].copy_from_slice(&chn.own_l[..len]);
            self.own[c][1][..len].copy_from_slice(&chn.own_r[..len]);
            sound |= !chn.idle();
        }
        // Stems (the app): each channel post fader, the tail added below.
        let stems_on = self
            .stems
            .as_ref()
            .is_some_and(|s| s.on && pos + len <= s.cap());
        self.master.stem_on = stems_on;
        if let Some(s) = self.stems.as_mut().filter(|_| stems_on) {
            for (c, chn) in core.iter().enumerate() {
                s.l[c][pos..pos + len].copy_from_slice(&chn.tap_l[..len]);
                s.r[c][pos..pos + len].copy_from_slice(&chn.tap_r[..len]);
            }
        }
        if self.tail {
            let any_solo_t = (0..CHANNELS).any(|c| self.tail_vals[ch(c, C_SOLO)] > 0.5);
            // The old patch rings out in its own time, but is gone at most
            // TAIL_MAX after the change: from TAIL_HOLD on it fades away.
            self.tail_age += len;
            let age = self.tail_age as f32 / self.sr;
            let fade = if age < TAIL_HOLD {
                1.0
            } else {
                10f32.powf(-4.0 * (age - TAIL_HOLD) / (TAIL_MAX - TAIL_HOLD))
            };
            let cxt = ChCtx {
                any_solo: any_solo_t,
                darkness: self.tail_vals[DARKNESS] * 0.01,
                fade,
                ..cx
            };
            let mut ringing = false;
            let core = &mut self.cores[1 - self.active];
            for (c, chn) in core.iter_mut().enumerate() {
                if chn.idle() {
                    continue;
                }
                chn.process(
                    &self.tail_vals,
                    &[],
                    &cxt,
                    (&mut ml[..len], &mut mr[..len]),
                    (&mut al[..len], &mut ar[..len]),
                    (&mut bl[..len], &mut br[..len]),
                );
                for i in 0..len {
                    self.own[c][0][i] += chn.own_l[i];
                    self.own[c][1][i] += chn.own_r[i];
                }
                if let Some(s) = self.stems.as_mut().filter(|_| stems_on) {
                    for i in 0..len {
                        s.l[c][pos + i] += chn.tap_l[i];
                        s.r[c][pos + i] += chn.tap_r[i];
                    }
                }
                ringing |= !chn.idle();
            }
            if age >= TAIL_MAX {
                // -80 dB: stop it.
                for chn in self.cores[1 - self.active].iter_mut() {
                    chn.reset(1);
                }
                ringing = false;
            }
            self.tail = ringing;
            sound |= ringing;
        }
        // PULSE plays with the host's transport, or always in the app.
        let run = (t.playing && t.beats.is_some()) || self.standalone;
        self.pulse.process(
            &self.vals,
            &self.shared,
            beats,
            self.meter,
            bpm,
            run,
            self.vals[DARKNESS] * 0.01,
            (&mut ml[..len], &mut mr[..len]),
            (&mut al[..len], &mut ar[..len]),
            (&mut bl[..len], &mut br[..len]),
        );
        sound |= !self.pulse.idle();
        // The loopers play into the mix, the sends and their channel's
        // own output, before the master bus.
        sound |= self.loops_chunk(len, pos, stems_on);
        let [ml, mr] = &mut self.main;
        let [al, ar] = &mut self.sa;
        let [bl, br] = &mut self.sb;
        self.any_sound = sound;
        self.master.process(
            &self.vals,
            t,
            beats,
            bpm,
            sound,
            (&mut ml[..len], &mut mr[..len]),
            (&mut al[..len], &mut ar[..len]),
            (&mut bl[..len], &mut br[..len]),
        );
        l.copy_from_slice(&ml[..len]);
        r.copy_from_slice(&mr[..len]);
        let _ = &self.tmp;
        for (c, (al, ar)) in aux.iter_mut().enumerate().take(CHANNELS) {
            let own = &self.own[c];
            al[pos..pos + len].copy_from_slice(&own[0][..len]);
            ar[pos..pos + len].copy_from_slice(&own[1][..len]);
        }
        if let Some((al, ar)) = aux.get_mut(CHANNELS) {
            // PULSE's own output.
            al[pos..pos + len].copy_from_slice(&self.pulse.own[0][..len]);
            ar[pos..pos + len].copy_from_slice(&self.pulse.own[1][..len]);
        }
        // Stems (the app): PULSE post fader and the master's FX return.
        if let Some(s) = self.stems.as_mut().filter(|_| stems_on) {
            use crate::stems::{FX_STEM, PULSE_STEM};
            s.l[PULSE_STEM][pos..pos + len].copy_from_slice(&self.pulse.tap[0][..len]);
            s.r[PULSE_STEM][pos..pos + len].copy_from_slice(&self.pulse.tap[1][..len]);
            s.l[FX_STEM][pos..pos + len].copy_from_slice(&self.master.fx_tap[0][..len]);
            s.r[FX_STEM][pos..pos + len].copy_from_slice(&self.master.fx_tap[1][..len]);
        }
    }

    fn publish(&self, bpm: f64) {
        let sc = &self.shared.scope;
        if sc.len() < scope::LEN {
            return;
        }
        let core = &self.cores[self.active];
        for (c, chn) in core.iter().enumerate() {
            let b = scope::CH + c * scope::CH_STRIDE;
            sc[b].set(chn.meter);
            let pk = sc[b + 1].get().max(chn.peak);
            sc[b + 1].set(pk);
            sc[b + 2].set(chn.held_count() as f32);
            for k in 0..5 {
                sc[b + 3 + k].set(chn.evolve[k]);
            }
        }
        sc[scope::MASTER_L].set(self.master.meter[0]);
        sc[scope::MASTER_R].set(self.master.meter[1]);
        sc[scope::REDUCTION].set(self.master.reduction_db);
        let prog = if self.morph_on && self.morph_len > 0.0 {
            (self.morph_pos / self.morph_len).min(1.0) as f32
        } else {
            1.0
        };
        sc[scope::MORPH].set(prog);
        sc[scope::MORPH_TO].set(self.morph_scene as f32);
        sc[scope::BPM].set(bpm as f32);
        sc[scope::BEATS].set(self.last_beats as f32);
        sc[scope::BANK_LEN].set(self.bank.as_ref().map(|b| b.patches.len()).unwrap_or(0) as f32);
        sc[scope::NOTE_ACT].set(self.notes_seen as f32);
        sc[scope::TAIL].set(if self.tail { 1.0 } else { 0.0 });
        if sc.len() >= scope::END {
            for w in 0..8 {
                let mut bits = 0u32;
                for b in 0..16 {
                    let k = w * 16 + b;
                    if (0..CHANNELS).any(|c| self.note_src[c][k] != 0) {
                        bits |= 1 << b;
                    }
                }
                sc[scope::KEYS + w].set(bits as f32);
            }
            sc[scope::IN_LEVEL].set(self.in_peak);
            sc[scope::IN_GATE_OPEN].set(self.gate_gain);
            let mut t = 0u32;
            for (c, on) in self.trig_on.iter().enumerate() {
                if *on {
                    t |= 1 << c;
                }
            }
            sc[scope::TRIG_ON].set(t as f32);
            sc[scope::FREEZE_LEVEL].set(self.master.x.freeze_level);
            let pu = &self.pulse;
            sc[scope::PULSE_RUN].set(if pu.running() { 1.0 } else { 0.0 });
            sc[scope::PULSE_PAT].set(pu.show_pat);
            sc[scope::PULSE_K].set(pu.show_k);
            sc[scope::PULSE_BAR].set(pu.show_bar_pos);
            sc[scope::PULSE_BAR_NO].set(pu.show_bar);
            sc[scope::PULSE_BARS].set(pu.show_bars);
            sc[scope::METER_NUM].set(self.tsig.0 as f32);
            sc[scope::METER_DEN].set(self.tsig.1 as f32);
            let pk = sc[scope::PULSE_METER].get().max(pu.meter);
            sc[scope::PULSE_METER].set(pk);
            let r = &self.rit;
            sc[scope::RIT_ON].set(if r.active { 1.0 } else { 0.0 });
            let setup = r.setup;
            sc[scope::RIT_POS].set(match setup {
                Some(st) if r.active => {
                    (r.pos * st.phrase_s / (ritual::PHRASE_BARS * self.meter.len.max(0.5))) as f32
                }
                _ => 0.0,
            });
            sc[scope::RIT_LEN].set(setup.map_or(0.0, |s| s.length_s as f32));
            sc[scope::RIT_LEVEL].set(match setup {
                Some(st) if r.active && r.k != u64::MAX => st.level(r.k),
                _ => 0.0,
            });
            let changes = r.active && !r.next.sounds_as(&r.st);
            sc[scope::RIT_NEXT].set(if r.active { r.next_s } else { -1.0 });
            sc[scope::RIT_NEXT_SCENE].set(if changes && r.next.scene != r.st.scene {
                r.next.scene as f32 + 1.0
            } else {
                0.0
            });
            sc[scope::RIT_NEXT_IN].set(if changes {
                (r.next.on & !r.st.on) as f32
            } else {
                0.0
            });
            sc[scope::RIT_NEXT_OUT].set(if changes {
                (r.st.on & !r.next.on) as f32
            } else {
                0.0
            });
            for i in 0..TARGETS {
                sc[scope::RIT_GAIN + i].set(r.ramps[i].at(r.clock));
            }
            let hold = r.hand.iter().cloned().fold(r.hand_scene, f64::max) - r.clock;
            sc[scope::RIT_HOLD].set((hold.max(0.0) * 60.0 / bpm.max(1.0)) as f32);
            sc[scope::KEY_SHIFT].set(self.rule.shift as f32 + 16.0);
            sc[scope::RIT_NEXT_SHIFT].set(r.next.shift as f32 + 16.0);
            sc[scope::RIT_ROOT].set(if r.nnotes.iter().any(|n| *n > 0) {
                let first = (0..CHANNELS).find(|c| r.nnotes[*c] > 0).unwrap_or(0);
                r.notes[first][0] as f32 + 1.0
            } else {
                0.0
            });
            // The voices' levels fall by themselves (a quarter second):
            // a max with the shown value held the first hit for good.
            for v in 0..PULSE_VOICES {
                sc[scope::PULSE_VLEV + v].set(pu.vlev[v]);
            }
        }
    }
}

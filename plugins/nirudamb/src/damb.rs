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
use crate::live::{self, Bank, Handoff, RecBuf};
use crate::master::Master;
use crate::params::*;
use crate::pulse::{Meter, Pulse};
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
    pub const END: usize = 128;
}

/// Where a note came from, for routing: `targets` bits (channels 0..5,
/// bit 6 PULSE, bit 7 the global controls) and a source id (device and MIDI channel)
/// so a note's off reaches the channels its on went to.
pub const TARGET_ALL: u32 = 0xff;
/// The source id of notes played in the editor.
pub const SRC_EDITOR: u16 = 0xffff;
/// Notes the app may route in one block.
pub const MAX_ROUTED: usize = 1024;

/// A trigger (`TRIG_BASE` data words): word 0 is
/// on << 31 | kind << 28 | number << 16 | (MIDI channel + 1) << 8 | threshold,
/// word 1 is toggle << 16 | velocity << 8 | key.
pub const TRIG_CC: u32 = 1;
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
    shared: Arc<Shared>,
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
    /// All sound off (CC 120): samples left of the fade to silence (0:
    /// none), after which every voice and tail starts afresh.
    hush: u32,
}

impl Damb {
    #[cfg(test)]
    pub fn hand_rooms(&self) -> u32 {
        self.hand.rooms.load(Ordering::Acquire)
    }

    pub fn new(sr: f32, shared: Arc<Shared>, hand: Arc<Handoff>) -> Self {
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

    fn take_inbox(&mut self) {
        if !self.hand.pending.load(Ordering::Acquire) {
            return;
        }
        // A second handle (no allocation), so the lock does not hold `self`.
        let hand = self.hand.clone();
        let Ok(mut inbox) = hand.inbox.try_lock() else {
            return;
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
        let beats = MORPH_BEATS[(self.vals[MORPH] as usize).min(MORPH_BEATS.len() - 1)];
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
                // The input is chosen, never stepped into.
                if s >= SRC_INPUT {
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

    pub fn panic(&mut self) {
        self.pulse.all_off();
        self.down = [false; 128];
        self.note_src = [[0; 128]; CHANNELS];
        self.trig_on = [false; CHANNELS];
        for c in 0..CHANNELS {
            self.push_ev(c, 0, Ev::AllOff);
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
                        if self.note_src[c][k] != 0 && self.note_src[c][k] != src {
                            // Another source holds this key here: it
                            // starts again, now owned by this source.
                            self.push_ev(c, at, Ev::Off(key));
                        }
                        self.note_src[c][k] = src;
                        self.push_ev(c, at, Ev::On(key, velocity));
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
                        self.push_ev(c, at, Ev::Off(key));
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
                        self.panic();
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
        // All sound off (a hard stop), all notes off (tails ring).
        if num == 120 || num == 123 {
            if global {
                if num == 120 {
                    self.sound_off();
                } else {
                    self.panic();
                }
            }
            return;
        }
        let prev = self.last_cc[num as usize];
        self.last_cc[num as usize] = v;
        self.shared.scope[scope::LAST_CC].set(num as f32 + 1.0);
        // MIDI learn: the editor named a target, the next controller takes it.
        let learn = self.shared.scope[scope::LEARN].get() as u32;
        if learn > 0 && num != 64 && global {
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
        match num {
            1 => self.send_to(ok, at, Ev::Wheel(v)),
            64 => self.send_to(ok, at, Ev::Sustain(v >= 0.5)),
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
                t if (t as usize) < COUNT => {
                    let id = t as usize;
                    let p = &PARAMS[id];
                    self.leave_morph(id);
                    self.perform(id, p.from_normalized(v));
                    self.scene2_take(id);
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
        self.take_inbox();
        self.morph_release_taken(values);
        // Take the host's values, except where a morph or a keyswitch has
        // just set one (it reaches the host after this block).
        let mut moved = 0;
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
                }
            }
        }
        // Many values at once (a restored state, a host setting every
        // parameter): they already are the sound, so a patch or scene that
        // moved with them is taken as it is, not loaded over them.
        if moved > BULK {
            self.patch_seen = self.vals[PATCH] as usize;
            self.scene_seen = self.vals[SCENE] as usize;
            self.scene2_base_all();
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
        let n = l.len().min(r.len());
        let mut ni = 0;
        let mut pos = 0;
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
                            self.push_ev(c, 0, Ev::On(k, vel));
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
            self.input(&l[pos..pos + len], &r[pos..pos + len]);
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
    }

    /// Waiting for audio: a Resample armed or recording, or a channel
    /// playing the input.
    pub fn listening(&self) -> bool {
        self.pulse.running()
            || self.rec.is_some()
            || self.rec_back.is_some()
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
        let src = (self.vals[RS_SOURCE] as usize).min(RS_SOURCES.len() - 1);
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
            // The voices' levels fall by themselves (a quarter second):
            // a max with the shown value held the first hit for good.
            for v in 0..PULSE_VOICES {
                sc[scope::PULSE_VLEV + v].set(pu.vlev[v]);
            }
        }
    }
}

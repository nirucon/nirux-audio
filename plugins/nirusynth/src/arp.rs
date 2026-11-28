//! The arpeggiator and step sequencer. Held keys go in; notes come out on
//! the exact sample they are due, on a grid of steps synced to the host
//! tempo: locked to the song position while the host plays, free running
//! at the host tempo otherwise. The optional pattern (16 steps saved with
//! the project) can rest, accent, tie and transpose each step.
use crate::params::*;
use niruaudio::plugin::Transport;

/// Steps in a pattern (data words).
pub const STEPS: usize = 16;
/// Keys the arpeggiator remembers.
pub const MAX_KEYS: usize = 16;

pub const OFF: usize = 0;
pub const UP: usize = 1;
pub const DOWN: usize = 2;
pub const UP_DOWN: usize = 3;
pub const RANDOM: usize = 4;
pub const AS_PLAYED: usize = 5;
pub const CHORD: usize = 6;

/// Pattern word bits. A word of zero is a plain step that plays.
pub const REST: u32 = 1;
pub const ACCENT: u32 = 2;
pub const TIE: u32 = 4;

pub fn step_on(w: u32) -> bool {
    w & REST == 0
}
pub fn accent(w: u32) -> bool {
    w & ACCENT != 0
}
pub fn tie(w: u32) -> bool {
    w & TIE != 0
}
/// The step's transpose in semitones (bits 8 to 15, signed).
pub fn transpose(w: u32) -> i32 {
    ((w >> 8) as u8 as i8 as i32).clamp(-12, 12)
}
pub fn with_transpose(w: u32, t: i32) -> u32 {
    (w & !0xff00) | (((t.clamp(-12, 12) as i8) as u8 as u32) << 8)
}
/// Build a step word.
pub fn word(on: bool, acc: bool, tied: bool, t: i32) -> u32 {
    let mut w = 0;
    if !on {
        w |= REST;
    }
    if acc {
        w |= ACCENT;
    }
    if tied {
        w |= TIE;
    }
    with_transpose(w, t)
}

/// Velocity of a plain sequencer step relative to the key; accents play
/// at full velocity.
pub const PLAIN_VELOCITY: f32 = 0.75;

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub mode: usize,
    /// Quarter notes per step.
    pub step_beats: f64,
    pub octaves: usize,
    /// Gate as a part of the step, 0.05 to 1.
    pub gate: f64,
    /// 0 to 1: every second step is late by up to half a step.
    pub swing: f64,
    /// Latch (or Drone Hold): released keys keep playing.
    pub latch: bool,
    pub seq: bool,
    pub steps: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mode: OFF,
            step_beats: 0.25,
            octaves: 1,
            gate: 0.5,
            swing: 0.0,
            latch: false,
            seq: false,
            steps: STEPS,
        }
    }
}

impl Settings {
    pub fn from_values(v: &[f32]) -> Self {
        Settings {
            mode: (v[ARP_MODE] as usize).min(ARP_MODES.len() - 1),
            step_beats: ARP_BEATS[(v[ARP_RATE] as usize).min(ARP_BEATS.len() - 1)],
            octaves: (v[ARP_OCT] as usize).min(3) + 1,
            gate: (v[ARP_GATE] as f64 * 0.01).clamp(0.05, 1.0),
            swing: (v[ARP_SWING] as f64 * 0.01).clamp(0.0, 1.0),
            latch: v[ARP_LATCH] >= 0.5 || v[HOLD] >= 0.5,
            seq: v[ARP_SEQ] >= 0.5,
            steps: (v[ARP_STEPS] as usize).min(STEPS - 1) + 1,
        }
    }
}

/// What the arpeggiator plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    On { key: u8, vel: f32 },
    Off { key: u8 },
}

/// A fixed buffer of notes out (no allocation on the audio thread). One
/// call never emits more than two full chords.
pub struct Outs {
    buf: [Out; 2 * MAX_KEYS + 8],
    pub n: usize,
}

impl Default for Outs {
    fn default() -> Self {
        Outs {
            buf: [Out::Off { key: 0 }; 2 * MAX_KEYS + 8],
            n: 0,
        }
    }
}

impl Outs {
    fn push(&mut self, o: Out) {
        if self.n < self.buf.len() {
            self.buf[self.n] = o;
            self.n += 1;
        }
    }
    pub fn as_slice(&self) -> &[Out] {
        &self.buf[..self.n]
    }
}

pub struct Arp {
    /// Keys in the order they were played, with their velocities.
    keys: [u8; MAX_KEYS],
    vels: [f32; MAX_KEYS],
    len: usize,
    /// Keys physically down (for latch).
    down: [bool; 128],
    /// The sustain pedal latches like Latch.
    pub pedal: bool,
    latched: bool,
    /// Notes the arpeggiator has on now.
    sounding: [u8; MAX_KEYS],
    n_sounding: usize,
    /// When they go off (absolute sample); None while tied.
    off_at: Option<u64>,
    /// Absolute sample at the start of the block.
    clock: u64,
    /// Beat at sample 0 of the block, and beats per sample.
    beat0: f64,
    bps: f64,
    sr: f64,
    locked: Option<bool>,
    next_k: i64,
    last_k: Option<i64>,
    /// Free running: the beat at the start of the next block.
    free_beat: f64,
    ptr: usize,
    /// When the first step of this run played.
    first_at: Option<u64>,
    last_idx: usize,
    rng: u32,
    /// The sequencer step that played last (for the display), or -1.
    pub step_now: i32,
    s: Settings,
    pattern: [u32; STEPS],
}

impl Default for Arp {
    fn default() -> Self {
        Self::new()
    }
}

impl Arp {
    pub fn new() -> Self {
        Arp {
            keys: [0; MAX_KEYS],
            vels: [0.0; MAX_KEYS],
            len: 0,
            down: [false; 128],
            pedal: false,
            latched: false,
            sounding: [0; MAX_KEYS],
            n_sounding: 0,
            off_at: None,
            clock: 0,
            beat0: 0.0,
            bps: 0.0,
            sr: 48000.0,
            locked: None,
            next_k: 0,
            last_k: None,
            free_beat: 0.0,
            ptr: 0,
            first_at: None,
            last_idx: usize::MAX,
            rng: 0x2545_F491,
            step_now: -1,
            s: Settings::default(),
            pattern: [0; STEPS],
        }
    }

    /// Forget everything (the caller has already silenced the voices).
    pub fn reset(&mut self) {
        let clock = self.clock;
        *self = Arp::new();
        self.clock = clock;
    }

    pub fn keys(&self) -> &[u8] {
        &self.keys[..self.len]
    }

    pub fn sounding(&self) -> &[u8] {
        &self.sounding[..self.n_sounding]
    }

    /// Quarter-note time of step `k` (odd steps late by the swing).
    fn time(&self, k: i64) -> f64 {
        let st = self.s.step_beats;
        let late = if k.rem_euclid(2) == 1 {
            self.s.swing * 0.5 * st
        } else {
            0.0
        };
        k as f64 * st + late
    }

    /// The first step at or after beat `b`.
    fn first_at_or_after(&self, b: f64) -> i64 {
        let mut k = (b / self.s.step_beats).floor() as i64 - 1;
        while self.time(k) < b {
            k += 1;
        }
        k
    }

    /// Sample (in the block) where the next step is due.
    fn tick_sample(&self) -> f64 {
        ((self.time(self.next_k) - self.beat0) / self.bps - 1e-6).ceil()
    }

    /// Start a block: settings, the pattern and the clock. A change between
    /// playing and stopped silences the arpeggio; a stop also forgets the
    /// keys, so nothing keeps playing after the song stops.
    pub fn begin_block(
        &mut self,
        s: Settings,
        pattern: &[u32; STEPS],
        t: &Transport,
        block_offset: usize,
        sr: f32,
        out: &mut Outs,
    ) {
        let old_step = self.s.step_beats;
        self.s = s;
        self.pattern = *pattern;
        self.sr = sr.max(1.0) as f64;
        self.bps = t.bpm().clamp(10.0, 999.0) / 60.0 / self.sr;
        let beats = t.beats.filter(|b| b.is_finite() && b.abs() < 1e12);
        let locked = t.playing && beats.is_some();
        if let Some(prev) = self.locked {
            if prev != locked {
                self.release_all(out);
                if prev {
                    self.len = 0;
                }
                self.last_k = None;
            }
        }
        self.locked = Some(locked);
        let latched = s.latch || self.pedal;
        if self.latched && !latched {
            self.unlatch(out);
        }
        self.latched = latched;
        if locked {
            self.beat0 = beats.unwrap_or(0.0) + block_offset as f64 * self.bps;
            // A step less than a sample before the block was not yet due
            // in the last one (steps fall on the first sample at or after
            // their time).
            let mut k = self.first_at_or_after(self.beat0 - self.bps);
            if let Some(last) = self.last_k {
                // Fired already, unless the song jumped back.
                if k <= last && self.time(last) <= self.beat0 + 0.5 * s.step_beats {
                    k = last + 1;
                }
            }
            self.next_k = k;
        } else {
            // A new rate keeps the place within the step.
            self.beat0 = self.free_beat * (s.step_beats / old_step);
        }
    }

    pub fn end_block(&mut self, n: usize) {
        self.clock += n as u64;
        if self.locked != Some(true) {
            self.free_beat = self.beat0 + n as f64 * self.bps;
        }
    }

    fn release_all(&mut self, out: &mut Outs) {
        for &k in &self.sounding[..self.n_sounding] {
            out.push(Out::Off { key: k });
        }
        self.n_sounding = 0;
        self.off_at = None;
    }

    /// Silence the arpeggio but keep the keys (a mode change).
    pub fn silence(&mut self, out: &mut Outs) {
        self.release_all(out);
        self.ptr = 0;
    }

    /// Latch released: drop the keys that are no longer down.
    fn unlatch(&mut self, out: &mut Outs) {
        let mut j = 0;
        for i in 0..self.len {
            if self.down[self.keys[i] as usize] {
                self.keys[j] = self.keys[i];
                self.vels[j] = self.vels[i];
                j += 1;
            }
        }
        self.len = j;
        self.emptied(out);
    }

    /// No keys left: a tied note ends now, a gated one at its gate.
    fn emptied(&mut self, out: &mut Outs) {
        if self.len == 0 && self.n_sounding > 0 && self.off_at.is_none() {
            self.release_all(out);
        }
    }

    pub fn key_on(&mut self, key: u8, vel: f32, pos: usize, out: &mut Outs) {
        let key = key.min(127);
        if self.latched && !self.down.iter().any(|d| *d) {
            // Latched: a new chord replaces the old one.
            self.len = 0;
        }
        self.down[key as usize] = true;
        let idle = self.len == 0;
        if let Some(i) = self.keys[..self.len].iter().position(|&k| k == key) {
            self.vels[i] = vel;
        } else {
            if self.len == MAX_KEYS {
                self.keys.copy_within(1.., 0);
                self.vels.copy_within(1.., 0);
                self.len -= 1;
            }
            self.keys[self.len] = key;
            self.vels[self.len] = vel;
            self.len += 1;
        }
        if idle {
            self.start(pos);
        } else {
            self.late_join(key, self.clock + pos as u64, out);
        }
    }

    pub fn key_off(&mut self, key: u8, out: &mut Outs) {
        let key = key.min(127);
        self.down[key as usize] = false;
        if self.latched {
            return;
        }
        if let Some(i) = self.keys[..self.len].iter().position(|&k| k == key) {
            self.keys.copy_within(i + 1..self.len, i);
            self.vels.copy_within(i + 1..self.len, i);
            self.len -= 1;
        }
        self.emptied(out);
    }

    pub fn set_pedal(&mut self, down: bool, out: &mut Outs) {
        self.pedal = down;
        let latched = self.s.latch || down;
        if self.latched && !latched {
            self.latched = false;
            self.unlatch(out);
        }
        self.latched = latched;
    }

    /// The first key after silence: restart the pattern. Free running, the
    /// first step plays at once; locked to the song, on the next step of the
    /// grid, or at once when the key came just after a step.
    fn start(&mut self, pos: usize) {
        self.ptr = 0;
        self.last_idx = usize::MAX;
        if self.locked == Some(true) {
            let b = self.beat0 + pos as f64 * self.bps;
            let k = self.first_at_or_after(b);
            let prev = k - 1;
            // 30 ms, at most a quarter of a step.
            let tol = (0.25 * self.s.step_beats).min(0.03 * self.bps * self.sr);
            if b - self.time(prev) <= tol {
                self.next_k = prev;
            } else {
                self.next_k = k;
            }
        } else {
            self.beat0 = -(pos as f64) * self.bps;
            self.next_k = 0;
            self.last_k = None;
        }
    }

    /// The sequencer step to light in the display, or -1.
    pub fn display_step(&self) -> i32 {
        if self.busy() && self.s.seq && self.s.mode != OFF {
            self.step_now
        } else {
            -1
        }
    }

    /// Whether the arpeggiator has anything to do.
    fn busy(&self) -> bool {
        self.len > 0 || self.n_sounding > 0
    }

    /// The next sample after `pos` where something is due (or `n`).
    pub fn next_event(&self, pos: usize, n: usize) -> usize {
        let mut at = n;
        if let Some(t) = self.off_at {
            let s = t.saturating_sub(self.clock) as usize;
            at = at.min(s.max(pos + 1));
        }
        if self.busy() {
            let s = self.tick_sample();
            if s < n as f64 {
                at = at.min((s.max(0.0) as usize).max(pos + 1));
            }
        }
        at
    }

    /// Play what is due at sample `pos` of the block: gate ends first, then
    /// the step.
    pub fn fire(&mut self, pos: usize, out: &mut Outs) {
        let now = self.clock + pos as u64;
        if let Some(t) = self.off_at {
            if t <= now {
                self.release_all(out);
            }
        }
        if self.tick_sample() > pos as f64 {
            return;
        }

        // Only the latest due step plays (after a jump several can be due).
        while self.time(self.next_k + 1) <= self.beat0 + pos as f64 * self.bps {
            self.next_k += 1;
        }
        let k = self.next_k;
        self.next_k += 1;
        self.last_k = Some(k);
        if self.busy() {
            self.tick(k, now, out);
        } else {
            self.step_now = -1;
        }
    }

    fn word_at(&self, k: i64) -> u32 {
        if self.s.seq {
            self.pattern[k.rem_euclid(self.s.steps as i64) as usize]
        } else {
            0
        }
    }

    /// When the note of step `k` ends: at its gate, or never while the
    /// next step ties it on.
    fn gate_end(&self, k: i64, now: u64) -> Option<u64> {
        let next = self.word_at(k + 1);
        if self.s.seq && step_on(next) && tie(next) {
            return None;
        }
        let dur = (self.time(k + 1) - self.time(k)) / self.bps;
        Some(now + (self.s.gate * dur).round().max(1.0) as u64)
    }

    fn next_rand(&mut self) -> u32 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.rng >> 8
    }

    /// The keys in playing order: low to high, or as played.
    fn order(&self) -> [usize; MAX_KEYS] {
        let mut order = [0usize; MAX_KEYS];
        for (i, o) in order.iter_mut().enumerate().take(self.len) {
            *o = i;
        }
        if self.s.mode != AS_PLAYED {
            let keys = self.keys;
            order[..self.len].sort_unstable_by_key(|&i| keys[i]);
        }
        order
    }

    /// Key `i` (an index into the held keys) at octave `oct` on a step
    /// with word `w`: the note and its velocity.
    fn note(&self, w: u32, i: usize, oct: usize) -> (u8, f32) {
        let shift = if self.s.seq { transpose(w) } else { 0 };
        let key = (self.keys[i] as i32 + 12 * oct as i32 + shift).clamp(0, 127) as u8;
        let v = self.vels[i];
        let vel = if !self.s.seq {
            v
        } else if accent(w) {
            1.0
        } else {
            v * PLAIN_VELOCITY
        };
        (key, vel)
    }

    /// Place `idx` of the run through the keys and octaves.
    fn note_at(&self, w: u32, idx: usize) -> (u8, f32) {
        let order = self.order();
        self.note(w, order[idx % self.len], idx / self.len)
    }

    fn sound(&mut self, key: u8, vel: f32, out: &mut Outs) {
        if !self.sounding[..self.n_sounding].contains(&key) && self.n_sounding < MAX_KEYS {
            out.push(Out::On { key, vel });
            self.sounding[self.n_sounding] = key;
            self.n_sounding += 1;
        }
    }

    /// A key that joins just after the first step of a run (the notes of
    /// a chord seldom arrive on the same sample): Chord adds it, the other
    /// orders replay the first step if it now starts on another note.
    fn late_join(&mut self, key: u8, now: u64, out: &mut Outs) {
        let (Some(t0), Some(k)) = (self.first_at, self.last_k) else {
            return;
        };
        if self.ptr != 1 || self.n_sounding == 0 || (now.saturating_sub(t0) as f64) > 0.03 * self.sr
        {
            return;
        }
        let w = self.word_at(k);
        match self.s.mode {
            CHORD => {
                if let Some(i) = self.keys[..self.len].iter().position(|&x| x == key) {
                    let (nk, nv) = self.note(w, i, 0);
                    self.sound(nk, nv, out);
                }
            }
            UP | DOWN | UP_DOWN => {
                let first = if self.s.mode == DOWN {
                    self.len * self.s.octaves.max(1) - 1
                } else {
                    0
                };
                let (nk, nv) = self.note_at(w, first);
                if nk != self.sounding[0] {
                    let off_at = self.off_at;
                    self.release_all(out);
                    self.sound(nk, nv, out);
                    self.last_idx = first;
                    self.off_at = off_at;
                }
            }
            _ => {}
        }
    }

    fn tick(&mut self, k: i64, now: u64, out: &mut Outs) {
        let w = self.word_at(k);
        self.step_now = if self.s.seq {
            k.rem_euclid(self.s.steps as i64) as i32
        } else {
            -1
        };
        if self.s.seq && step_on(w) && tie(w) && self.n_sounding > 0 {
            // Tied: the note goes on through this step.
            self.off_at = self.gate_end(k, now);
            return;
        }
        self.release_all(out);
        if !step_on(w) || self.len == 0 {
            return;
        }
        if self.ptr == 0 {
            self.first_at = Some(now);
        }
        let octaves = self.s.octaves.max(1);
        if self.s.mode == CHORD {
            let oct = self.ptr % octaves;
            for i in 0..self.len {
                let (key, vel) = self.note(w, i, oct);
                self.sound(key, vel, out);
            }
        } else {
            let total = self.len * octaves;
            let p = self.ptr;
            let idx = match self.s.mode {
                DOWN => total - 1 - p % total,
                UP_DOWN if total > 1 => {
                    let cycle = 2 * total - 2;
                    let q = p % cycle;
                    if q < total {
                        q
                    } else {
                        cycle - q
                    }
                }
                RANDOM if total > 1 => {
                    let mut i = self.next_rand() as usize % total;
                    if i == self.last_idx {
                        i = (i + 1 + self.next_rand() as usize % (total - 1)) % total;
                    }
                    i
                }
                _ => p % total,
            };
            self.last_idx = idx;
            let (key, vel) = self.note_at(w, idx);
            self.sound(key, vel, out);
        }
        self.ptr = self.ptr.wrapping_add(1);
        self.off_at = self.gate_end(k, now);
    }
}

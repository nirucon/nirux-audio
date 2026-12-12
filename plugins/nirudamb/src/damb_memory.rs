//! The engine's side of the 0.22 memory features: the six decaying
//! loopers, DESCENT and the gestures. A child of `damb`, so it reaches the
//! engine's own state; nothing here allocates or locks.
use super::*;
use crate::descent::{
    self, GestPhase, GestRun, Map, DESC_SLOTS, GEST_POINTS, GEST_SLOTS, GEST_WORDS,
};
use crate::looper::{self, Looper, Phase, Settings};

/// Learned controllers: looper `c` pressed (`LEARN_LOOP + c`) or cleared
/// (`LEARN_LOOP_CLEAR + c`), gesture `k` pressed (`LEARN_GEST + k`).
pub const LEARN_LOOP: u32 = 0xffe0;
pub const LEARN_LOOP_CLEAR: u32 = 0xffe8;
pub const LEARN_GEST: u32 = 0xffd0;

/// DESCENT on the audio thread: the patch's mapping, the smoothed amount
/// and the values it laid over for the block being rendered.
pub struct DescRun {
    pub map: Map,
    pub amount: f32,
    /// (id, the value under it, the value laid over).
    saved: [(u16, f32, f32); DESC_SLOTS],
    nsaved: usize,
    words: [u32; DESC_SLOTS],
}

impl DescRun {
    pub fn new() -> Self {
        Self {
            map: Map::default(),
            amount: 0.0,
            saved: [(0, 0.0, 0.0); DESC_SLOTS],
            nsaved: 0,
            words: [0; DESC_SLOTS],
        }
    }
}

/// The engine's loopers, their sources' scratch and DESCENT and the
/// gestures (in one box, so `Damb` grows by a pointer).
pub struct Memory {
    pub loops: [Looper; CHANNELS],
    /// The `LP_STATE` each looper last acted on.
    pub seen: [usize; CHANNELS],
    /// A looper waits for its buffer (asked of the loader).
    pub waiting: u32,
    pub mix: [[f32; CHUNK]; 2],
    pub out: [[f32; CHUNK]; 2],
    pub bar_at: Option<usize>,
    pub desc: DescRun,
    pub gest: [GestRun; GEST_SLOTS],
    /// The beat of the block's start (for the hands on gestures).
    pub beats: f64,
    /// 0.23: copies of the loops on their way to the loader (a plugin's
    /// state, CHOP TO PULSE), filled `SNAP_CHUNK` frames a block.
    pub snap: [Option<Box<crate::live::SnapBuf>>; CHANNELS],
}

/// Frames of a loop copied out per block (a 32 s loop at 48 kHz takes
/// about 94 blocks).
pub const SNAP_CHUNK: usize = 16384;

impl Memory {
    pub fn new(sr: f32) -> Box<Self> {
        Box::new(Self {
            loops: std::array::from_fn(|c| Looper::new(sr, 0x10 + c as u32)),
            seen: [looper::L_EMPTY; CHANNELS],
            waiting: 0,
            mix: [[0.0; CHUNK]; 2],
            out: [[0.0; CHUNK]; 2],
            bar_at: None,
            desc: DescRun::new(),
            gest: [GestRun::default(); GEST_SLOTS],
            beats: 0.0,
            snap: Default::default(),
        })
    }
}

fn gest_header(k: usize) -> usize {
    GEST_BASE + k * GEST_WORDS
}

impl Damb {
    // ------------------------------------------------------------ loopers

    /// Once a block: the loopers' state parameters and the editor's
    /// presses (`scope::LOOP_PRESS`).
    pub(super) fn loops_block(&mut self, bpm: f64) {
        let sc = &self.shared.scope;
        if sc.len() >= scope::END {
            let press = sc[scope::LOOP_PRESS].get() as u32;
            if press != 0 {
                sc[scope::LOOP_PRESS].set(0.0);
                for c in 0..CHANNELS {
                    if press >> (c + 8) & 1 == 1 {
                        self.perform(lp(c, LP_STATE), looper::L_EMPTY as f32);
                    } else if press >> c & 1 == 1 {
                        self.loop_press(c);
                    }
                }
            }
        }
        for c in 0..CHANNELS {
            let st = self.vals[lp(c, LP_STATE)] as usize;
            let seen = self.mem.seen[c];
            let phase = self.mem.loops[c].phase;
            // The recording ended by itself: Record becomes Play.
            if seen == looper::L_RECORD && st == looper::L_RECORD && phase == Phase::Playing {
                self.mem.seen[c] = looper::L_PLAY;
                self.perform(lp(c, LP_STATE), looper::L_PLAY as f32);
                continue;
            }
            if st == seen {
                continue;
            }
            match st {
                looper::L_EMPTY => self.mem.loops[c].clear(),
                looper::L_RECORD => {
                    if self.mem.loops[c].buf.is_none() {
                        // Ask the loader for a buffer; try again next block.
                        self.mem.waiting |= 1 << c;
                        continue;
                    }
                    if phase == Phase::Recording {
                        self.mem.loops[c].close();
                    } else {
                        let bars = looper::LOOP_BAR_COUNT[(self.vals[lp(c, LP_BARS)] as usize)
                            .min(looper::LOOP_BAR_COUNT.len() - 1)];
                        let cap = self.mem.loops[c].capacity();
                        let frames = looper::loop_frames(bars, self.meter.len, bpm, self.sr, cap);
                        self.mem.loops[c].arm(frames);
                    }
                }
                looper::L_PLAY | looper::L_DUB => match phase {
                    Phase::Stopped => self.mem.loops[c].play(),
                    Phase::Recording => self.mem.loops[c].close(),
                    Phase::Empty | Phase::Armed => {
                        // Nothing to play yet: it stays silent (and shows
                        // EMPTY). The value stands as set: a host that
                        // sets it gets it back, with or without audio.
                        self.mem.loops[c].clear();
                    }
                    _ => {}
                },
                _ => self.mem.loops[c].stop(),
            }
            self.mem.seen[c] = st;
        }
        let want = self.mem.waiting;
        if want != 0 {
            if let Some(s) = self.shared.scope.get(scope::LOOP_WANT) {
                s.set(want as f32);
            }
        }
    }

    /// A pedal, a learned controller or Ctrl+number: record, then (at once,
    /// or the next press ends a recording early at the bar line) play,
    /// overdub, play.
    pub(super) fn loop_press(&mut self, c: usize) {
        let st = self.vals[lp(c, LP_STATE)] as usize;
        let ph = self.mem.loops[c].phase;
        let empty = !self.mem.loops[c].has_loop() && st != looper::L_RECORD;
        let next = match st {
            _ if empty => looper::L_RECORD,
            looper::L_EMPTY => looper::L_RECORD,
            looper::L_RECORD if ph == Phase::Recording => {
                self.mem.loops[c].close();
                return;
            }
            looper::L_RECORD => looper::L_EMPTY,
            looper::L_PLAY => looper::L_DUB,
            looper::L_DUB => looper::L_PLAY,
            _ => looper::L_PLAY,
        };
        self.perform(lp(c, LP_STATE), next as f32);
    }

    /// Buffers from the loader.
    pub(super) fn loops_inbox(&mut self, inbox: &mut crate::live::Inbox) {
        for c in 0..CHANNELS {
            // 0.23: a copy to fill, and a loop from the plugin's state.
            if self.mem.snap[c].is_none() {
                self.mem.snap[c] = inbox.snap[c].take();
            }
            if inbox.restore_trash[c].is_none() {
                if let Some((b, n)) = inbox.restore[c].take() {
                    inbox.restore_trash[c] = self.mem.loops[c].restore_buf(b, n);
                    self.mem.waiting &= !(1 << c);
                    let st = self.vals[lp(c, LP_STATE)] as usize;
                    let has = self.mem.loops[c].has_loop();
                    // As saved: a loop that played plays again from the
                    // next bar line, else it waits stopped.
                    let next = if !has {
                        looper::L_EMPTY
                    } else if st == looper::L_PLAY || st == looper::L_DUB {
                        self.mem.loops[c].play();
                        looper::L_PLAY
                    } else {
                        looper::L_STOP
                    };
                    self.mem.seen[c] = next;
                    if st != next {
                        self.perform(lp(c, LP_STATE), next as f32);
                    }
                }
            }
            if let Some(b) = inbox.loops[c].take() {
                let m = &mut *self.mem;
                if m.loops[c].buf.is_none() {
                    m.loops[c].buf = Some(b);
                    m.waiting &= !(1 << c);
                    if m.waiting == 0 {
                        if let Some(s) = self.shared.scope.get(scope::LOOP_WANT) {
                            s.set(0.0);
                        }
                    }
                } else {
                    // Not asked for twice; give it back.
                    inbox.loops[c] = Some(b);
                }
            }
        }
    }

    /// 0.23: copy a piece of each loop the loader asked for; a finished
    /// copy goes back through the inbox (`try_lock`: never waits).
    pub(super) fn loops_snap(&mut self) {
        let m = &mut *self.mem;
        let mut finished = 0u32;
        for c in 0..CHANNELS {
            let Some(job) = m.snap[c].as_mut() else {
                continue;
            };
            let lp = &m.loops[c];
            let src = lp.buf.as_ref().filter(|_| lp.has_loop() && lp.len > 0);
            let Some(src) = src else {
                job.len = 0;
                job.filled = 0;
                finished |= 1 << c;
                continue;
            };
            if !job.started || job.len != lp.len.min(job.l.len()) {
                job.started = true;
                job.len = lp.len.min(job.l.len()).min(src.l.len());
                job.filled = 0;
                job.gen = lp.gen;
            }
            let a = job.filled;
            let b = (a + SNAP_CHUNK).min(job.len);
            job.l[a..b].copy_from_slice(&src.l[a..b]);
            job.r[a..b].copy_from_slice(&src.r[a..b]);
            job.filled = b;
            if b >= job.len {
                finished |= 1 << c;
            }
        }
        if finished == 0 {
            return;
        }
        let hand = self.hand.clone();
        let Ok(mut inbox) = hand.inbox.try_lock() else {
            return;
        };
        for c in 0..CHANNELS {
            if finished >> c & 1 == 1 && inbox.snap_done[c].is_none() {
                inbox.snap_done[c] = self.mem.snap[c].take();
            }
        }
    }

    /// Any looper sounding or about to.
    pub fn loops_live(&self) -> bool {
        self.mem
            .loops
            .iter()
            .any(|l| l.buf.is_some() && (l.phase != Phase::Empty || l.peak > 0.0))
    }

    /// The loopers for one chunk: their sources are the channel (its
    /// post-fader output), the input, or the mix before the master bus;
    /// they play into the mix and the channel's sends and own output.
    pub(super) fn loops_chunk(&mut self, len: usize, pos: usize, stems_on: bool) -> bool {
        if !self.loops_live() {
            return false;
        }
        let bar_at = self.mem.bar_at;
        let m = &mut *self.mem;
        m.mix[0][..len].copy_from_slice(&self.main[0][..len]);
        m.mix[1][..len].copy_from_slice(&self.main[1][..len]);
        let mut sound = false;
        for c in 0..CHANNELS {
            if m.loops[c].buf.is_none() {
                continue;
            }
            let v = &self.vals;
            let st = v[lp(c, LP_STATE)] as usize;
            let s = Settings {
                decay: v[lp(c, LP_DECAY)] * 0.01,
                character: v[lp(c, LP_CHAR)] as usize,
                hold: v[lp(c, LP_HOLD)] >= 0.5,
                level: if v[lp(c, LP_LEVEL)] <= PARAMS[lp(c, LP_LEVEL)].min + 1e-3 {
                    0.0
                } else {
                    db_to_gain(v[lp(c, LP_LEVEL)])
                },
                dub: st == looper::L_DUB,
            };
            let [ol, or] = &mut m.out;
            ol[..len].fill(0.0);
            or[..len].fill(0.0);
            let chn = &self.cores[self.active][c];
            let (il, ir): (&[f32], &[f32]) = match v[lp(c, LP_SOURCE)] as usize {
                1 => (&self.in_l[..len], &self.in_r[..len]),
                2 => (&m.mix[0][..len], &m.mix[1][..len]),
                _ => (&chn.tap_l[..len], &chn.tap_r[..len]),
            };
            m.loops[c].process((il, ir), (&mut ol[..len], &mut or[..len]), bar_at, &s);
            if m.loops[c].peak <= 0.0 {
                continue;
            }
            sound = true;
            let sa = v[ch(c, C_SEND_A)] * 0.01;
            let sb = v[ch(c, C_SEND_B)] * 0.01;
            for i in 0..len {
                let (a, b) = (ol[i], or[i]);
                self.main[0][i] += a;
                self.main[1][i] += b;
                self.sa[0][i] += a * sa;
                self.sa[1][i] += b * sa;
                self.sb[0][i] += a * sb;
                self.sb[1][i] += b * sb;
                self.own[c][0][i] += a;
                self.own[c][1][i] += b;
            }
            // The app's stems: a loop is part of its channel's stem.
            if let Some(st) = self.stems.as_mut().filter(|_| stems_on) {
                for i in 0..len {
                    st.l[c][pos + i] += ol[i];
                    st.r[c][pos + i] += or[i];
                }
            }
        }
        sound
    }

    /// Stop every loop (panic); they keep what they hold.
    pub(super) fn loops_stop(&mut self) {
        for c in 0..CHANNELS {
            let st = self.vals[lp(c, LP_STATE)] as usize;
            if st == looper::L_PLAY || st == looper::L_DUB {
                self.mem.loops[c].stop();
                self.mem.seen[c] = looper::L_STOP;
                self.perform(lp(c, LP_STATE), looper::L_STOP as f32);
            } else if st == looper::L_RECORD {
                self.mem.loops[c].clear();
                self.mem.seen[c] = looper::L_EMPTY;
                self.perform(lp(c, LP_STATE), looper::L_EMPTY as f32);
            }
        }
    }

    // ------------------------------------------------------------ DESCENT

    /// Once a block: the patch's mapping (its words, or the factory
    /// mapping from the patch as it is now).
    pub(super) fn desc_block(&mut self) {
        let d = &mut self.mem.desc;
        let mut changed = false;
        for (k, word) in d.words.iter_mut().enumerate().take(DESC_SLOTS) {
            let w = self.shared.data_get(DESC_BASE + k);
            changed |= w != *word;
            *word = w;
        }
        if changed || !d.map.user {
            d.map = descent::mapping(&d.words, &self.vals);
        }
    }

    /// Lay DESCENT over the values for the chunk about to be rendered.
    pub(super) fn desc_on(&mut self, len: usize) {
        let want = self.vals[DESCENT] * 0.01;
        let d = &mut self.mem.desc;
        // About 30 ms to follow a jump.
        let k = 1.0 - (-(len as f32) / (0.03 * self.sr)).exp();
        d.amount += (want - d.amount) * k;
        if (d.amount - want).abs() < 1e-4 {
            d.amount = want;
        }
        d.nsaved = 0;
        if d.amount <= 0.0 {
            return;
        }
        let mut out = [(0u16, 0.0f32); DESC_SLOTS];
        let n = descent::target(&self.vals, &d.map, d.amount, &mut out);
        for &(id, x) in &out[..n] {
            let i = id as usize;
            d.saved[d.nsaved] = (id, self.vals[i], x);
            d.nsaved += 1;
            self.vals[i] = x;
        }
    }

    /// Take DESCENT off again (a value the engine set meanwhile stays).
    pub(super) fn desc_off(&mut self) {
        let d = &mut self.mem.desc;
        for &(id, base, x) in &d.saved[..d.nsaved] {
            let i = id as usize;
            if self.vals[i] == x {
                self.vals[i] = base;
            }
        }
        d.nsaved = 0;
    }

    // ------------------------------------------------------------ gestures

    fn gest_point(&self, k: usize, i: usize) -> u8 {
        let w = self.shared.data_get(gest_header(k) + 1 + i / 4);
        (w >> ((i % 4) * 8)) as u8
    }

    fn gest_write(&self, k: usize, from: Option<usize>, i: usize, v: u8) {
        let set = |j: usize| {
            let at = gest_header(k) + 1 + j / 4;
            let sh = (j % 4) * 8;
            let w = self.shared.data_get(at);
            self.shared
                .data_set(at, (w & !(0xff << sh)) | (v as u32) << sh);
        };
        match from {
            Some(l) if l != i => {
                let mut j = (l + 1) % GEST_POINTS;
                for _ in 0..GEST_POINTS {
                    set(j);
                    if j == i {
                        break;
                    }
                    j = (j + 1) % GEST_POINTS;
                }
            }
            _ => set(i),
        }
    }

    fn gest_value(&self, k: usize, phase: f64) -> f32 {
        let x = phase.rem_euclid(1.0) * GEST_POINTS as f64;
        let i = x.floor() as usize % GEST_POINTS;
        let f = (x - x.floor()) as f32;
        let a = self.gest_point(k, i) as f32;
        let b = self.gest_point(k, (i + 1) % GEST_POINTS) as f32;
        (a + (b - a) * f) / 255.0
    }

    fn gest_set_header(&self, k: usize, g: descent::Gest) {
        self.shared.data_set(gest_header(k), g.pack());
    }

    /// The bar line at or before `beats`.
    fn bar_floor(&self, beats: f64) -> f64 {
        let m = self.meter;
        m.origin + ((beats - m.origin) / m.len + 1e-9).floor() * m.len
    }

    /// A gesture's loop in beats.
    fn gest_len(&self, g: &descent::Gest) -> f64 {
        descent::GEST_BAR_COUNT[g.bars.min(3)] * self.meter.len.max(0.5)
    }

    /// The patch's gestures as stored: those left on play from this bar.
    pub(super) fn gest_patch(&mut self, beats: f64) {
        let start = self.bar_floor(beats);
        for k in 0..GEST_SLOTS {
            let g = descent::Gest::unpack(self.shared.data_get(gest_header(k)));
            let r = &mut self.mem.gest[k];
            *r = GestRun::default();
            if g.on && g.recorded && g.target.is_some() {
                r.phase = GestPhase::Playing;
                r.start = start;
            }
        }
    }

    pub(super) fn gest_cmd(&mut self, k: usize, cmd: u32, beats: f64) {
        let mut g = descent::Gest::unpack(self.shared.data_get(gest_header(k)));
        let cmd = if cmd == descent::G_PRESS {
            match self.mem.gest[k].phase {
                GestPhase::Idle if g.recorded => descent::G_PLAY,
                GestPhase::Idle => descent::G_RECORD,
                GestPhase::Armed => descent::G_STOP,
                GestPhase::Recording => return,
                GestPhase::Playing => descent::G_STOP,
            }
        } else {
            cmd
        };
        match cmd {
            descent::G_RECORD => {
                if g.target.is_none() {
                    g.target = Some(DESCENT);
                    self.gest_set_header(k, g);
                }
                let r = &mut self.mem.gest[k];
                r.phase = GestPhase::Armed;
                r.last = None;
            }
            descent::G_PLAY if g.recorded && g.target.is_some() => {
                let start = self.bar_floor(beats);
                let r = &mut self.mem.gest[k];
                r.phase = GestPhase::Playing;
                r.start = start;
                g.on = true;
                self.gest_set_header(k, g);
            }
            descent::G_STOP => {
                let r = &mut self.mem.gest[k];
                r.phase = GestPhase::Idle;
                r.dub = false;
                g.on = false;
                self.gest_set_header(k, g);
            }
            descent::G_DUB => {
                let r = &mut self.mem.gest[k];
                r.dub = !r.dub;
            }
            descent::G_CLEAR => {
                self.mem.gest[k] = GestRun::default();
                g.recorded = false;
                g.on = false;
                self.gest_set_header(k, g);
                for w in 1..GEST_WORDS {
                    self.shared.data_set(gest_header(k) + w, 0);
                }
            }
            _ => {}
        }
    }

    /// A hand moved parameter `id`: a gesture on it waits a bar (or, in
    /// overdub, writes the hand's moves).
    pub(super) fn gest_hand(&mut self, id: usize) {
        let until = self.mem.beats + self.meter.len.max(0.5);
        for k in 0..GEST_SLOTS {
            let g = descent::Gest::unpack(self.shared.data_get(gest_header(k)));
            // While recording the hand is what is recorded.
            if g.target == Some(id) && self.mem.gest[k].phase == GestPhase::Playing {
                self.mem.gest[k].hand_until = until;
            }
        }
    }

    /// One chunk of the gestures: commands, recording, playing.
    pub(super) fn gest_chunk(&mut self, beats: f64, bar_at: Option<usize>, bpm: f64) {
        self.mem.beats = beats;
        if self.shared.scope.len() >= scope::END {
            for k in 0..GEST_SLOTS {
                let s = &self.shared.scope[scope::GEST_CMD + k];
                let cmd = s.get() as u32;
                if cmd != descent::G_NONE {
                    s.set(0.0);
                    self.gest_cmd(k, cmd, beats);
                }
            }
        }
        let spb = 60.0 / bpm.max(1.0) * self.sr as f64;
        for k in 0..GEST_SLOTS {
            let r = self.mem.gest[k];
            if r.phase == GestPhase::Idle {
                continue;
            }
            let mut g = descent::Gest::unpack(self.shared.data_get(gest_header(k)));
            let Some(id) = g.target else {
                self.mem.gest[k] = GestRun::default();
                continue;
            };
            let glen = self.gest_len(&g);
            match r.phase {
                GestPhase::Armed => {
                    if let Some(o) = bar_at {
                        let r = &mut self.mem.gest[k];
                        r.phase = GestPhase::Recording;
                        r.start = beats + o as f64 / spb;
                        r.last = None;
                    }
                }
                GestPhase::Recording => {
                    let ph = (beats - r.start) / glen;
                    if ph < 0.0 {
                        continue;
                    }
                    let v = descent::to_point(PARAMS[id].to_normalized(self.vals[id]));
                    if ph >= 1.0 {
                        // Round: the last points up to the end.
                        self.gest_write(k, r.last, GEST_POINTS - 1, v);
                        g.recorded = true;
                        g.on = true;
                        self.gest_set_header(k, g);
                        let r = &mut self.mem.gest[k];
                        r.phase = GestPhase::Playing;
                        r.start += glen;
                        r.dub = false;
                    } else {
                        let i = ((ph * GEST_POINTS as f64) as usize).min(GEST_POINTS - 1);
                        self.gest_write(k, r.last, i, v);
                        self.mem.gest[k].last = Some(i);
                    }
                }
                GestPhase::Playing => {
                    let ph = ((beats - r.start) / glen).rem_euclid(1.0);
                    let i = ((ph * GEST_POINTS as f64) as usize).min(GEST_POINTS - 1);
                    if beats < r.hand_until {
                        if r.dub {
                            let v = descent::to_point(PARAMS[id].to_normalized(self.vals[id]));
                            self.gest_write(k, r.last, i, v);
                            self.mem.gest[k].last = Some(i);
                        }
                        continue;
                    }
                    self.mem.gest[k].last = None;
                    let n = self.gest_value(k, ph);
                    let x = PARAMS[id].from_normalized(n);
                    if (x - self.vals[id]).abs() > 1e-6 {
                        self.perform(id, x);
                        self.scene2_take(id);
                        if id == SCENE {
                            self.scene_change(x as usize, bpm);
                        }
                    }
                }
                GestPhase::Idle => {}
            }
        }
    }

    // ------------------------------------------------------------ scope

    pub(super) fn memory_publish(&self) {
        let sc = &self.shared.scope;
        if sc.len() < scope::END {
            return;
        }
        for (c, l) in self.mem.loops.iter().enumerate() {
            let ph = match l.phase {
                Phase::Empty => 0.0,
                Phase::Armed => 1.0,
                Phase::Recording => 2.0,
                Phase::Playing => 3.0,
                Phase::Cued => 4.0,
                Phase::Stopped => 5.0,
            };
            let wait = if self.mem.waiting >> c & 1 == 1 {
                1.0
            } else {
                ph
            };
            sc[scope::LOOP_PHASE + c].set(wait);
            sc[scope::LOOP_POS + c].set(l.progress());
            sc[scope::LOOP_PASS + c].set(l.passes.min(9999) as f32);
            sc[scope::LOOP_PEAK + c].set(l.peak);
            sc[scope::LOOP_LEN + c].set(l.len as f32 / self.sr);
            sc[scope::LOOP_GEN + c].set((l.gen & 0xff_ffff) as f32);
        }
        sc[scope::DESC_AMOUNT].set(self.mem.desc.amount);
        sc[scope::DESC_USER].set(if self.mem.desc.map.user { 1.0 } else { 0.0 });
        for k in 0..GEST_SLOTS {
            let r = &self.mem.gest[k];
            let g = descent::Gest::unpack(self.shared.data_get(gest_header(k)));
            let ph = match r.phase {
                GestPhase::Idle => 0.0,
                GestPhase::Armed => 1.0,
                GestPhase::Recording => 2.0,
                GestPhase::Playing if r.dub => 4.0,
                GestPhase::Playing => 3.0,
            };
            sc[scope::GEST_STATE + k].set(ph);
            let pos = if r.phase == GestPhase::Idle {
                0.0
            } else {
                ((self.mem.beats - r.start) / self.gest_len(&g)).rem_euclid(1.0) as f32
            };
            sc[scope::GEST_POS + k].set(pos);
        }
    }
}

//! PULSE: the rhythm channel. Eight dark drum voices and NIRUBEAT's step
//! clock, both from the kit (`niruaudio::engines::beat`), and the PULSE
//! bus (saturation, an old sampler, tape wear, pump, crush, a swept
//! filter, a short room, softening, an FX slot).
//!
//! Patterns live in the data words (`PULSE_MAP`, `PULSE_PAT_BASE`): see
//! `params.rs`. Each scene names the pattern it plays; a change of scene
//! (or of the variation, or a fill) takes effect on the next bar. Steps
//! are counted from the start of the song, so every voice's own length
//! (polymeter) lines up the same way on every pass and in every bounce.
use crate::channel::CHUNK;
use crate::fx::FxSlot;
use crate::params::*;
use crate::sampler::SampleData;
use niruaudio::engines::beat::clock::{hash, unit, Clock, Groove, Hit, StepHit};
use niruaudio::engines::beat::pulse::{PulseHit, PulseVoice};
use niruaudio::engines::beat::pulse_fx::{PulseFx, PulseFxParams};
use niruaudio::shared::Shared;
use std::sync::Arc;

/// Step resolutions of a pattern: names and length in quarter notes.
pub const RES_NAMES: [&str; 4] = ["1/16", "1/8", "1/16T", "1/32"];
pub const RES_BEATS: [f64; 4] = [0.25, 0.5, 1.0 / 6.0, 0.125];
/// Velocity of each code (1..7; 0 is off).
pub fn code_velocity(code: u32) -> f32 {
    (code.min(7) as f32 / 7.0).max(0.0)
}
/// Probability of each code.
pub const PROBS: [f32; 4] = [1.0, 0.75, 0.5, 0.25];
pub const PROB_NAMES: [&str; 4] = ["100 %", "75 %", "50 %", "25 %"];
pub const RATCHET_NAMES: [&str; 4] = ["1", "Flam", "2", "3"];
/// The step a click turns on: velocity code 5.
pub const DEFAULT_VEL: u32 = 5;
/// Scene map value: no rhythm in this scene.
pub const MAP_NONE: u32 = 0xf;

// ------------------------------------------------------------- data words

/// One step of one voice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// 0 = off, 1..7 velocity.
    pub vel: u32,
    /// `PROBS` index.
    pub prob: u32,
    /// `RATCHET_NAMES` index.
    pub ratchet: u32,
}

/// A voice's lane: seven bit planes of 64 steps, two words each.
pub type Lane = [u32; PAT_PLANES * 2];

pub fn pattern_base(p: usize) -> usize {
    PULSE_PAT_BASE + p.min(PULSE_PATTERNS - 1) * PAT_WORDS
}

pub fn lane_base(p: usize, v: usize) -> usize {
    pattern_base(p) + PAT_HEADER + v.min(PULSE_VOICES - 1) * PAT_PLANES * 2
}

pub fn lane_step(lane: &Lane, s: usize) -> Step {
    let s = s % PAT_STEPS;
    let (w, b) = (s / 32, s % 32);
    let bit = |plane: usize| (lane[plane * 2 + w] >> b) & 1;
    Step {
        vel: bit(0) | bit(1) << 1 | bit(2) << 2,
        prob: bit(3) | bit(4) << 1,
        ratchet: bit(5) | bit(6) << 1,
    }
}

pub fn lane_set(lane: &mut Lane, s: usize, st: Step) {
    let s = s % PAT_STEPS;
    let (w, b) = (s / 32, s % 32);
    let vals = [
        st.vel & 1,
        st.vel >> 1 & 1,
        st.vel >> 2 & 1,
        st.prob & 1,
        st.prob >> 1 & 1,
        st.ratchet & 1,
        st.ratchet >> 1 & 1,
    ];
    for (plane, v) in vals.iter().enumerate() {
        let word = &mut lane[plane * 2 + w];
        *word = (*word & !(1 << b)) | (v & 1) << b;
    }
}

pub fn read_lane(shared: &Shared, p: usize, v: usize) -> Lane {
    let b = lane_base(p, v);
    std::array::from_fn(|i| shared.data_get(b + i))
}

/// An editor edit (undo step, marks the project changed); not for the
/// audio thread.
pub fn write_lane(shared: &Shared, p: usize, v: usize, lane: &Lane) {
    let b = lane_base(p, v);
    for (i, w) in lane.iter().enumerate() {
        shared.data_edit(b + i, *w);
    }
}

pub fn step(shared: &Shared, p: usize, v: usize, s: usize) -> Step {
    lane_step(&read_lane(shared, p, v), s)
}

pub fn set_step(shared: &Shared, p: usize, v: usize, s: usize, st: Step) {
    let mut l = read_lane(shared, p, v);
    lane_set(&mut l, s, st);
    write_lane(shared, p, v, &l);
}

/// A pattern's header words: (resolution, eight lengths 1..64).
pub fn decode_header(w: [u32; PAT_HEADER]) -> (usize, [usize; PULSE_VOICES]) {
    let res = (w[0] & 3) as usize;
    let lens = std::array::from_fn(|v| {
        let x = (w[1 + v / 4] >> ((v % 4) * 8)) & 0x7f;
        if x == 0 {
            16
        } else {
            (x as usize).min(PAT_STEPS)
        }
    });
    (res, lens)
}

pub fn encode_header(res: usize, lens: &[usize; PULSE_VOICES]) -> [u32; PAT_HEADER] {
    let mut w = [res as u32 & 3, 0, 0];
    for (v, l) in lens.iter().enumerate() {
        let x = if *l == 16 {
            0
        } else {
            (*l).clamp(1, PAT_STEPS) as u32
        };
        w[1 + v / 4] |= x << ((v % 4) * 8);
    }
    w
}

pub fn header(shared: &Shared, p: usize) -> (usize, [usize; PULSE_VOICES]) {
    let b = pattern_base(p);
    decode_header(std::array::from_fn(|i| shared.data_get(b + i)))
}

/// An editor edit, like `write_lane`.
pub fn set_header(shared: &Shared, p: usize, res: usize, lens: &[usize; PULSE_VOICES]) {
    let b = pattern_base(p);
    for (i, w) in encode_header(res, lens).iter().enumerate() {
        shared.data_edit(b + i, *w);
    }
}

/// The pattern scene `s` plays (None: no rhythm).
pub fn scene_pattern(shared: &Shared, s: usize) -> Option<usize> {
    decode_map(shared.data_get(PULSE_MAP + s.min(SCENE_COUNT - 1)))
}

pub fn decode_map(w: u32) -> Option<usize> {
    match w {
        0 => Some(0),
        1..=8 => Some(w as usize - 1),
        _ => None,
    }
}

/// An editor edit, like `write_lane`.
pub fn set_scene_pattern(shared: &Shared, s: usize, p: Option<usize>) {
    let w = match p {
        Some(p) => p.min(7) as u32 + 1,
        None => MAP_NONE,
    };
    shared.data_edit(PULSE_MAP + s.min(SCENE_COUNT - 1), w);
}

/// Whether a pattern has any step on.
pub fn pattern_used(shared: &Shared, p: usize) -> bool {
    (0..PULSE_VOICES).any(|v| {
        let l = read_lane(shared, p, v);
        l[..6].iter().any(|w| *w != 0)
    })
}

/// A lane as text: one character per step, "." off, "1" to "7" the
/// velocity; "a" to "g" the same at 50 % probability; "A" to "G" the same
/// as a two-hit ratchet. Returns the lane and its length.
pub fn parse_lane(text: &str) -> (Lane, usize) {
    let mut lane = [0u32; PAT_PLANES * 2];
    let mut n = 0;
    for ch in text.chars().filter(|c| !c.is_whitespace() && *c != '|') {
        if n >= PAT_STEPS {
            break;
        }
        let st = match ch {
            '1'..='7' => Step {
                vel: ch as u32 - '0' as u32,
                ..Default::default()
            },
            'a'..='g' => Step {
                vel: ch as u32 - 'a' as u32 + 1,
                prob: 2,
                ratchet: 0,
            },
            'A'..='G' => Step {
                vel: ch as u32 - 'A' as u32 + 1,
                prob: 0,
                ratchet: 2,
            },
            _ => Step::default(),
        };
        lane_set(&mut lane, n, st);
        n += 1;
    }
    (lane, n.max(1))
}

/// The data words a pattern written as text makes, for presets:
/// "res=1/16 v1=9... v2=..." (voices 1..8, `parse_lane` text).
pub fn pattern_words(text: &str) -> Result<Vec<u32>, String> {
    let mut words = vec![0u32; PAT_WORDS];
    let mut res = 0;
    let mut lens = [16usize; PULSE_VOICES];
    for item in text.split_whitespace() {
        let (k, v) = item
            .split_once('=')
            .ok_or_else(|| format!("{item}: key=value"))?;
        if k == "res" {
            res = RES_NAMES
                .iter()
                .position(|r| *r == v)
                .ok_or_else(|| format!("res {v}?"))?;
            continue;
        }
        let vi: usize = k
            .strip_prefix('v')
            .and_then(|n| n.parse().ok())
            .filter(|n| (1..=PULSE_VOICES).contains(n))
            .ok_or_else(|| format!("{k}: v1 to v8"))?;
        let (lane, n) = parse_lane(v);
        lens[vi - 1] = n;
        let b = PAT_HEADER + (vi - 1) * PAT_PLANES * 2;
        words[b..b + PAT_PLANES * 2].copy_from_slice(&lane);
    }
    words[..PAT_HEADER].copy_from_slice(&encode_header(res, &lens));
    Ok(words)
}

// ------------------------------------------------------------- engine

/// Hits the clock may hand over in one stretch.
const MAX_HITS: usize = 192;
/// Live hits (notes, the editor) in one chunk.
const MAX_LIVE: usize = 32;

/// A pattern as the audio thread plays it for one bar.
#[derive(Clone, Copy)]
struct BarPat {
    bar: i64,
    pat: Option<usize>,
    /// The step index (from the song start) its step 0 sits on.
    anchor: i64,
    res: usize,
    lens: [usize; PULSE_VOICES],
    lanes: [Lane; PULSE_VOICES],
}

impl BarPat {
    fn none(bar: i64) -> Self {
        BarPat {
            bar,
            pat: None,
            anchor: 0,
            res: 0,
            lens: [16; PULSE_VOICES],
            lanes: [[0; PAT_PLANES * 2]; PULSE_VOICES],
        }
    }
}

pub struct Pulse {
    sr: f32,
    voices: Vec<PulseVoice>,
    vbuf: Vec<f32>,
    bus: [Vec<f32>; 2],
    send: [Vec<f32>; 2],
    clock: Clock,
    hits: Vec<Hit>,
    live: [(u32, u8, f32); MAX_LIVE],
    nlive: usize,
    /// The voices' samples (None: the synthesized sound).
    pub samples: [Option<Arc<SampleData>>; PULSE_VOICES],
    cur: Box<BarPat>,
    prev: Box<BarPat>,
    running: bool,
    /// A fill asked for (live): played on the next bar.
    pub fill_ask: bool,
    fx: Box<PulseFx>,
    slot: Box<FxSlot>,
    /// Smoothed gains: (left, right, fx send) per voice, the bus level.
    g: [[f32; 3]; PULSE_VOICES],
    level: f32,
    started: bool,
    quiet: u32,
    seed: u32,
    hit_count: u64,
    /// Samples processed since it was made (for the tests' hit log).
    pos: u64,
    /// Hits played per voice (since it was made).
    pub played: [u64; PULSE_VOICES],
    /// Tests: every hit as (sample, voice, velocity), within capacity.
    #[cfg(test)]
    pub log: Vec<(u64, usize, f32)>,
    // For the editor.
    pub meter: f32,
    pub vlev: [f32; PULSE_VOICES],
    /// Playing pattern (+1, 0 none) and the step position in it.
    pub show_pat: f32,
    pub show_k: f32,
    pub show_bar_pos: f32,
}

impl Pulse {
    pub fn new(sr: f32) -> Self {
        Pulse {
            sr,
            voices: (0..PULSE_VOICES)
                .map(|v| PulseVoice::new(sr, 0x5150 + v as u32 * 977))
                .collect(),
            vbuf: vec![0.0; CHUNK],
            bus: [vec![0.0; CHUNK], vec![0.0; CHUNK]],
            send: [vec![0.0; CHUNK], vec![0.0; CHUNK]],
            clock: Clock::new(),
            hits: vec![Hit::default(); MAX_HITS],
            live: [(0, 0, 0.0); MAX_LIVE],
            nlive: 0,
            samples: Default::default(),
            cur: Box::new(BarPat::none(i64::MIN)),
            prev: Box::new(BarPat::none(i64::MIN)),
            running: false,
            fill_ask: false,
            fx: Box::new(PulseFx::new(sr, 0x9e11)),
            slot: Box::new(FxSlot::new(sr, 0x7a11)),
            g: [[0.0; 3]; PULSE_VOICES],
            level: 0.0,
            started: false,
            quiet: u32::MAX,
            seed: 1,
            hit_count: 0,
            pos: 0,
            played: [0; PULSE_VOICES],
            #[cfg(test)]
            log: Vec::with_capacity(16384),
            meter: 0.0,
            vlev: [0.0; PULSE_VOICES],
            show_pat: 0.0,
            show_k: 0.0,
            show_bar_pos: 0.0,
        }
    }

    /// Nothing sounds, nothing will until PULSE runs or a voice is played.
    pub fn idle(&self) -> bool {
        !self.running && self.quiet > (self.sr * 2.0) as u32 && self.nlive == 0
    }

    /// The sequencer runs (it must be called even in silence).
    pub fn running(&self) -> bool {
        self.running
    }

    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            v.reset();
        }
        self.fx.reset();
        self.slot.reset();
        self.clock = Clock::new();
        *self.cur = BarPat::none(i64::MIN);
        *self.prev = BarPat::none(i64::MIN);
        self.nlive = 0;
        self.quiet = u32::MAX;
        self.vlev = [0.0; PULSE_VOICES];
    }

    /// Stop every voice at once (panic), quickly faded.
    pub fn all_off(&mut self) {
        for v in self.voices.iter_mut() {
            v.choke(5.0);
        }
        self.nlive = 0;
        self.fill_ask = false;
    }

    pub fn set_seed(&mut self, seed: u32) {
        self.seed = seed;
    }

    /// A voice played live (a note, the editor), `at` samples into the
    /// next chunk.
    pub fn play(&mut self, at: u32, voice: usize, vel: f32) {
        if self.nlive < MAX_LIVE && voice < PULSE_VOICES {
            self.live[self.nlive] = (at, voice as u8, vel.clamp(0.0, 1.0));
            self.nlive += 1;
        }
    }

    /// A voice's sample changed: let what it played go first.
    pub fn sample_changed(&mut self, v: usize) {
        if let Some(x) = self.voices.get_mut(v) {
            x.choke(4.0);
        }
    }

    /// The pattern bar `bar` plays.
    fn choose(&mut self, vals: &[f32], shared: &Shared, bar: i64) -> Option<usize> {
        if !self.running {
            return None;
        }
        let scene = (vals[SCENE] as usize).min(SCENE_COUNT - 1);
        let base = scene_pattern(shared, scene)?;
        let n = FILL_BARS[(vals[P_FILL] as usize).min(FILL_BARS.len() - 1)];
        let fill = std::mem::take(&mut self.fill_ask) || (n > 0 && (bar + 1).rem_euclid(n) == 0);
        if fill && pattern_used(shared, PAT_FILL) {
            return Some(PAT_FILL);
        }
        let var = match vals[P_VAR] as usize {
            1 => true,
            2 => bar.rem_euclid(2) == 1,
            3 => bar.rem_euclid(4) == 3,
            _ => false,
        };
        if var && pattern_used(shared, PAT_VAR) {
            return Some(PAT_VAR);
        }
        Some(base)
    }

    fn load_bar(&mut self, vals: &[f32], shared: &Shared, bar: i64) {
        let pat = self.choose(vals, shared, bar);
        std::mem::swap(&mut self.cur, &mut self.prev);
        let c = &mut *self.cur;
        c.bar = bar;
        c.pat = pat;
        if let Some(p) = pat {
            let (res, lens) = header(shared, p);
            c.res = res;
            c.lens = lens;
            for (v, lane) in c.lanes.iter_mut().enumerate() {
                *lane = read_lane(shared, p, v);
            }
            // The fill starts on its bar; the rest count from the song's
            // start (their own lengths line up the same on every pass).
            let q = RES_BEATS[res];
            c.anchor = if p == PAT_FILL {
                (bar as f64 * 4.0 / q).ceil() as i64
            } else {
                0
            };
        }
    }

    /// One chunk: `beats` is the song position at its start (quarter
    /// notes), `run` whether the transport lets PULSE play. Adds into the
    /// main bus and the two sends.
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        vals: &[f32],
        shared: &Shared,
        beats: f64,
        bpm: f64,
        run: bool,
        darkness: f32,
        main: (&mut [f32], &mut [f32]),
        sa: (&mut [f32], &mut [f32]),
        sb: (&mut [f32], &mut [f32]),
    ) {
        let n = main.0.len().min(CHUNK);
        let pos0 = self.pos;
        self.pos += n as u64;
        let was = self.running;
        self.running = run && vals[P_RUN] >= 0.5;
        if self.running && !was {
            // Starting: this bar's pattern at once.
            self.cur.bar = i64::MIN;
            self.prev.bar = i64::MIN;
            self.clock.stop();
        }
        if !self.running && self.idle_now() {
            self.quiet = self.quiet.saturating_add(n as u32);
            self.vlev = [0.0; PULSE_VOICES];
            self.meter = 0.0;
            self.show_pat = 0.0;
            return;
        }
        let dp = bpm / 60.0 / self.sr as f64;
        let mut nh = 0usize;
        if self.running {
            // Split at a bar line, so each part reads one bar's pattern.
            let bar0 = (beats / 4.0 + 1e-9).floor() as i64;
            let next_bar = (bar0 + 1) as f64 * 4.0;
            let split = (((next_bar - beats) / dp).ceil().max(0.0) as usize).min(n);
            for (from, len) in [(0usize, split), (split, n - split)] {
                if len == 0 {
                    continue;
                }
                let p0 = beats + from as f64 * dp;
                let bar = (p0 / 4.0 + 1e-9).floor() as i64;
                if bar != self.cur.bar {
                    self.load_bar(vals, shared, bar);
                }
                if !self.clock.advance(p0, len, dp) {
                    continue;
                }
                let g = Groove {
                    step_beats: RES_BEATS[self.cur.res],
                    swing: (vals[P_SWING] * 0.01).clamp(0.0, 1.0) as f64,
                    humanize: (vals[P_HUMAN] * 0.01).clamp(0.0, 1.0) as f64,
                    bpm,
                    steps: None,
                    salt: self.seed as u64,
                };
                let (cur, prev) = (&*self.cur, &*self.prev);
                let q = g.step_beats;
                let step_of = |v: usize, k: i64| -> Option<StepHit> {
                    // The bar this step belongs to picks its pattern.
                    let b = ((k as f64 * q) / 4.0 + 1e-9).floor() as i64;
                    let bp = if b < cur.bar && prev.bar == b {
                        prev
                    } else {
                        cur
                    };
                    bp.pat?;
                    if bp.res != cur.res {
                        return None;
                    }
                    let len = bp.lens[v].max(1) as i64;
                    let s = (k - bp.anchor).rem_euclid(len) as usize;
                    let st = lane_step(&bp.lanes[v], s);
                    if st.vel == 0 {
                        return None;
                    }
                    Some(StepHit {
                        velocity: code_velocity(st.vel),
                        accent: st.vel == 7,
                        prob: PROBS[st.prob as usize & 3],
                        ratchet: st.ratchet as u8,
                        index: s,
                    })
                };
                let mut count = 0;
                self.clock.hits_in(
                    p0,
                    len,
                    dp,
                    &g,
                    PULSE_VOICES,
                    step_of,
                    &mut self.hits[nh..],
                    &mut count,
                );
                for h in self.hits[nh..nh + count].iter_mut() {
                    h.offset += from;
                }
                nh += count;
            }
            let q = RES_BEATS[self.cur.res];
            self.show_pat = self.cur.pat.map(|p| p as f32 + 1.0).unwrap_or(0.0);
            self.show_k = ((beats / q).floor() as i64 - self.cur.anchor) as f32;
            self.show_bar_pos = (beats.rem_euclid(4.0)) as f32;
        } else {
            self.clock.stop();
            self.show_pat = 0.0;
        }
        // Live hits join the sequencer's.
        for i in 0..self.nlive {
            let (at, v, vel) = self.live[i];
            if nh < self.hits.len() {
                self.hits[nh] = Hit {
                    offset: (at as usize).min(n.saturating_sub(1)),
                    voice: v as usize,
                    velocity: vel,
                    accent: false,
                    step: usize::MAX,
                };
                nh += 1;
            }
        }
        self.nlive = 0;
        // In time order (insertion sort: no allocation).
        for i in 1..nh {
            let mut j = i;
            while j > 0 && self.hits[j - 1].offset > self.hits[j].offset {
                self.hits.swap(j - 1, j);
                j -= 1;
            }
        }
        self.render(vals, nh, n, darkness, beats, dp, main, sa, sb, pos0);
    }

    fn idle_now(&self) -> bool {
        self.nlive == 0 && self.quiet > (self.sr * 2.0) as u32
    }

    #[allow(clippy::too_many_arguments)]
    fn render(
        &mut self,
        vals: &[f32],
        nh: usize,
        n: usize,
        darkness: f32,
        beats: f64,
        dp: f64,
        main: (&mut [f32], &mut [f32]),
        sa: (&mut [f32], &mut [f32]),
        sb: (&mut [f32], &mut [f32]),
        pos0: u64,
    ) {
        let _ = pos0;
        let [bl, br] = &mut self.bus;
        let [fl, fr] = &mut self.send;
        bl[..n].fill(0.0);
        br[..n].fill(0.0);
        fl[..n].fill(0.0);
        fr[..n].fill(0.0);
        let k = if self.started {
            1.0 - (-(n as f32) / (0.01 * self.sr)).exp()
        } else {
            1.0
        };
        let mut any = false;
        // Chokes first: a hit cuts the other voices of its group at its
        // own time (approximated to the chunk; the cut is a short fade).
        for v in 0..PULSE_VOICES {
            let vv = |r| vals[pv(v, r)];
            let muted = vv(PV_MUTE) > 0.5;
            let sample = self.samples[v].as_deref();
            let smp: &[f32] = sample.map(|s| &s.l[..]).unwrap_or(&[]);
            let ratio = sample
                .map(|s| s.rate as f64 / self.sr as f64)
                .unwrap_or(1.0);
            let vbuf = &mut self.vbuf[..n];
            vbuf.fill(0.0);
            let mut at = 0usize;
            for h in self.hits[..nh].iter().filter(|h| h.voice == v) {
                let o = h.offset.min(n);
                if o > at {
                    self.voices[v].render(&mut vbuf[at..o], smp);
                    at = o;
                }
                if muted {
                    continue;
                }
                let sens = vv(PV_VEL) * 0.01;
                let vel = 1.0 - sens * (1.0 - h.velocity.clamp(0.0, 1.0));
                self.hit_count = self.hit_count.wrapping_add(1);
                let seed = hash(self.seed as u64, v as u64, self.hit_count) | 1;
                let hit = PulseHit {
                    voice: v,
                    variant: vv(PV_VARIANT) as usize,
                    tune: vv(PV_TUNE),
                    decay: vv(PV_DECAY),
                    tone: vv(PV_TONE) * 0.01,
                    velocity: vel,
                    seed,
                    sample: sample.is_some(),
                };
                self.voices[v].trigger(&hit, ratio);
                self.played[v] += 1;
                #[cfg(test)]
                if self.log.len() < self.log.capacity() {
                    self.log.push((pos0 + o as u64, v, vel));
                }
                self.vlev[v] = self.vlev[v].max(vel);
                let group = vv(PV_CHOKE) as usize;
                if group > 0 {
                    for w in 0..PULSE_VOICES {
                        if w != v && vals[pv(w, PV_CHOKE)] as usize == group {
                            // The other voices are rendered after or
                            // before: cut them now (a short fade).
                            self.voices[w].choke(6.0);
                        }
                    }
                }
            }
            if at < n {
                self.voices[v].render(&mut vbuf[at..n], smp);
            }
            if !self.voices[v].active() && self.g[v][0] == 0.0 && muted {
                continue;
            }
            // Drive, level, pan and the FX send, smoothed.
            let drive = vv(PV_DRIVE) * 0.01;
            let lvl = if vv(PV_LEVEL) <= PARAMS[pv(v, PV_LEVEL)].min + 0.01 {
                0.0
            } else {
                niruaudio::dsp::db_to_gain(vv(PV_LEVEL))
            };
            let pan = (vv(PV_PAN) * 0.01).clamp(-1.0, 1.0);
            let th = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
            let want = [
                lvl * th.cos(),
                lvl * th.sin(),
                (vv(PV_FX) * 0.01).clamp(0.0, 1.0),
            ];
            let g0 = self.g[v];
            for (g, w) in self.g[v].iter_mut().zip(want) {
                *g += (w - *g) * k;
            }
            let g1 = self.g[v];
            let dg = 1.0 + 6.0 * drive;
            let dn = 1.0 / soft_sat(dg);
            let mut peak = 0.0f32;
            for i in 0..n {
                let t = (i + 1) as f32 / n as f32;
                let mut x = vbuf[i];
                if drive > 0.001 {
                    x = soft_sat(x * dg) * dn;
                }
                peak = peak.max(x.abs());
                let gl = g0[0] + (g1[0] - g0[0]) * t;
                let gr = g0[1] + (g1[1] - g0[1]) * t;
                let s = g0[2] + (g1[2] - g0[2]) * t;
                let (l, r) = (x * gl, x * gr);
                bl[i] += l * (1.0 - s);
                br[i] += r * (1.0 - s);
                fl[i] += l * s;
                fr[i] += r * s;
            }
            any |= peak > 1e-5 || self.voices[v].active();
            self.vlev[v] *= 0.0f32.max(1.0 - n as f32 / (0.25 * self.sr));
        }
        // The FX slot on what the voices send.
        let fx = vals[P_FX] as usize;
        if fx != FX_OFF || !self.slot.off() {
            self.slot.process(
                fx,
                vals[P_FX_AMOUNT] * 0.01,
                vals[P_FX_COLOR] * 0.01,
                vals[P_FX_MIX] * 0.01,
                55.0,
                darkness,
                &mut fl[..n],
                &mut fr[..n],
            );
        }
        for i in 0..n {
            bl[i] += fl[i];
            br[i] += fr[i];
        }
        // The bus.
        let p = PulseFxParams {
            sat_kind: vals[P_SAT_KIND] as usize,
            sat: vals[P_SAT] * 0.01,
            bits: vals[P_BITS] as usize,
            rate: vals[P_RATE] as usize,
            wear: vals[P_WEAR] * 0.01,
            pump: vals[P_PUMP] * 0.01,
            crush: vals[P_CRUSH] * 0.01,
            cutoff: vals[P_CUTOFF] * 0.01,
            reso: vals[P_RESO] * 0.01,
            sweep: vals[P_SWEEP] * 0.01,
            sweep_beats: SYNC_BEATS[(vals[P_SWEEP_RATE] as usize).min(SYNC_BEATS.len() - 1)],
            room: vals[P_ROOM] * 0.01,
            soften: vals[P_SOFTEN] * 0.01,
        };
        let tail = (PulseFx::tail_s(&p) * self.sr) as u32;
        if any {
            self.quiet = 0;
        } else {
            self.quiet = self.quiet.saturating_add(n as u32);
        }
        if self.quiet > tail + (0.1 * self.sr) as u32 && !self.running {
            // Silent and the bus has rung out.
            self.meter = 0.0;
            self.started = true;
            return;
        }
        self.fx.process(&p, beats, dp, &mut bl[..n], &mut br[..n]);
        let on = vals[P_MUTE] < 0.5 && vals[P_LEVEL] > PARAMS[P_LEVEL].min + 0.01;
        let want = if on {
            niruaudio::dsp::db_to_gain(vals[P_LEVEL])
        } else {
            0.0
        };
        let l0 = self.level;
        self.level += (want - self.level) * k;
        let l1 = self.level;
        let (sa_amt, sb_amt) = (vals[P_SEND_A] * 0.01, vals[P_SEND_B] * 0.01);
        let (ml, mr) = main;
        let (al, ar) = sa;
        let (xl, xr) = sb;
        let mut pk = 0.0f32;
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let g = l0 + (l1 - l0) * t;
            let (l, r) = (bl[i] * g, br[i] * g);
            pk = pk.max(l.abs()).max(r.abs());
            ml[i] += l;
            mr[i] += r;
            al[i] += l * sa_amt;
            ar[i] += r * sa_amt;
            xl[i] += l * sb_amt;
            xr[i] += r * sb_amt;
        }
        self.meter = pk.max(self.meter * 0.9);
        self.started = true;
    }

    /// Seconds PULSE may ring after its last hit.
    pub fn tail_s(vals: &[f32]) -> f32 {
        let p = PulseFxParams {
            room: vals[P_ROOM] * 0.01,
            wear: vals[P_WEAR] * 0.01,
            ..Default::default()
        };
        3.0 + PulseFx::tail_s(&p)
    }
}

fn soft_sat(x: f32) -> f32 {
    x / (1.0 + x.abs())
}

/// A random draw for tests and the editor (re-exported clock maths).
pub fn chance(a: u64, b: u64, c: u64) -> f64 {
    unit(hash(a, b, c))
}

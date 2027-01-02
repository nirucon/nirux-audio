//! The player: keeps the clock, asks the composer for each lane's steps,
//! humanizes them and hands the notes to the host. It never leaves a
//! note hanging: everything it started ends when the transport stops or
//! jumps, when Run goes off, and when a setting that changes what plays
//! (key, seed, a lane's channel or octave) moves.
use crate::gen::{self, Cfg, Held, Scratch};
use crate::params::*;
use niruaudio::music::unit;
use niruaudio::plugin::{sort_events, Note, NoteKind, Transport};
use niruaudio::shared::Shared;
use std::sync::Arc;

/// Notes waiting for their time (ons and offs).
const PENDING: usize = 256;
/// Notes out per block.
pub const OUT_MAX: usize = 1024;

/// The editor's view (`Shared::scope`).
pub mod scope {
    pub const RUN: usize = 0;
    pub const NOW: usize = 1;
    pub const BAR: usize = 2;
    pub const CYCLE: usize = 3;
    pub const CYCLE_N: usize = 4;
    pub const ROOT: usize = 5;
    pub const COUNT: usize = 6;
    pub const HELD: usize = 7;
    pub const SEED: usize = 8;
    /// The `NOW` the notes were worked out at.
    pub const VIEW_NOW: usize = 9;
    /// Notes: lane, key, start and end (quarter notes from now).
    pub const NOTES: usize = 16;
    pub const NOTE_MAX: usize = 120;
    pub const END: usize = NOTES + 4 * NOTE_MAX;
}

/// How much is drawn either side of now, in bars.
pub const VIEW_BARS: f64 = 4.0;

#[derive(Clone, Copy, Default)]
struct Pend {
    at: f64,
    ch: u8,
    key: u8,
    on: bool,
    vel: f32,
}

pub struct Engine {
    shared: Arc<Shared>,
    sr: f32,
    pending: [Pend; PENDING],
    npend: usize,
    sounding: [u128; 16],
    pub out: Vec<Note>,
    free_beats: f64,
    last_end: Option<f64>,
    sig: u64,
    held: [bool; 128],
    last_key: Option<u8>,
    view_at: Option<(u64, u64)>,
    publish_left: usize,
    was_hold: bool,
    /// The last step each lane played (its index), so a step on a block
    /// edge is never played twice.
    last_step: [Option<i64>; ALL_LANES],
}

fn sig_of(values: &[f32]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |v: f32| h = (h ^ v.to_bits() as u64).wrapping_mul(0x100_0000_01b3);
    for i in [
        RUN, CLOCK, ROOT, SCALE, SEED, LOCK, CYCLE, FOLLOW, SIZE, WALK, DRONE,
    ] {
        add(values[i]);
    }
    // DUNGEON (1.21): what changes the notes that play.
    for i in [
        MODE, VOICING, FAN_ON, FAN_CH, FAN_RATE, FAN_FIG, FAN_OCT, DBL_ON, DBL_CH, DBL_INT, DRM_ON,
        DRM_CH, DRM_FIG,
    ] {
        if let Some(v) = values.get(i) {
            add(*v);
        }
    }
    for l in 0..LANES {
        for p in [L_ON, L_CHANNEL, L_RATE, L_OCTAVE] {
            add(values[lane(l, p)]);
        }
    }
    h
}

impl Engine {
    pub fn new(sr: f32, shared: Arc<Shared>) -> Self {
        Engine {
            shared,
            sr,
            pending: [Pend::default(); PENDING],
            npend: 0,
            sounding: [0; 16],
            out: Vec::with_capacity(OUT_MAX),
            free_beats: 0.0,
            last_end: None,
            sig: 0,
            held: [false; 128],
            last_key: None,
            view_at: None,
            publish_left: 0,
            was_hold: false,
            last_step: [None; ALL_LANES],
        }
    }

    pub fn reset(&mut self) {
        self.npend = 0;
        self.sounding = [0; 16];
        self.out.clear();
        self.free_beats = 0.0;
        self.last_end = None;
        self.held = [false; 128];
        self.view_at = None;
        self.last_step = [None; ALL_LANES];
    }

    pub fn running(&self) -> bool {
        self.last_end.is_some()
    }

    fn emit(&mut self, offset: u32, ch: u8, key: u8, on: bool, vel: f32) {
        if self.out.len() >= OUT_MAX {
            return;
        }
        let bit = 1u128 << key;
        let ch = ch & 15;
        if on {
            self.sounding[ch as usize] |= bit;
            self.out.push(Note {
                offset,
                channel: ch,
                kind: NoteKind::On {
                    key,
                    velocity: vel.clamp(1.0 / 127.0, 1.0),
                },
            });
        } else if self.sounding[ch as usize] & bit != 0 {
            self.sounding[ch as usize] &= !bit;
            self.out.push(Note {
                offset,
                channel: ch,
                kind: NoteKind::Off { key, velocity: 0.0 },
            });
        }
    }

    /// End everything this plugin started.
    fn all_off(&mut self, offset: u32) {
        for ch in 0..16u8 {
            let mut s = self.sounding[ch as usize];
            while s != 0 {
                let key = s.trailing_zeros() as u8;
                s &= s - 1;
                self.emit(offset, ch, key, false, 0.0);
            }
        }
        self.npend = 0;
    }

    fn held_now(&self, follow: usize) -> (Option<u8>, Held) {
        let mut held = Held::default();
        if follow == FOL_CHORD {
            for k in 0..128u8 {
                if self.held[k as usize] {
                    let pc = k % 12;
                    let n = held.n as usize;
                    if n < 8 && !held.pcs[..n].contains(&pc) {
                        held.pcs[n] = pc;
                        held.n += 1;
                    }
                }
            }
            let root = if held.n > 0 { Some(held.pcs[0]) } else { None };
            return (root, held);
        }
        if follow == FOL_ROOT {
            return (self.last_key.map(|k| k % 12), held);
        }
        (None, held)
    }

    fn push(&mut self, p: Pend) -> bool {
        if self.npend >= PENDING {
            return false;
        }
        self.pending[self.npend] = p;
        self.npend += 1;
        true
    }

    pub fn process(&mut self, values: &[f32], tr: &Transport, notes: &[Note], n: usize) {
        self.out.clear();
        let follow = values[FOLLOW].round() as usize;
        let thru = values[THRU] >= 0.5;
        for nt in notes {
            match nt.kind {
                NoteKind::On { key, .. } => {
                    self.held[key as usize & 127] = true;
                    self.last_key = Some(key);
                }
                NoteKind::Off { key, .. } | NoteKind::Choke { key } => {
                    self.held[key as usize & 127] = false;
                }
                NoteKind::AllOff { .. } => {
                    // The host's panic ends what NIRUOMEN plays too.
                    self.held = [false; 128];
                    self.all_off(nt.offset);
                }
                _ => {}
            }
            if thru && self.out.len() < OUT_MAX {
                self.out.push(*nt);
            }
        }
        // The clock.
        let run = values[RUN] >= 0.5;
        let free = values[CLOCK].round() as usize == CLK_FREE;
        let (playing, b0, bpm, bar) = if !run {
            (false, 0.0, 120.0, 4.0)
        } else if free {
            let i = (values[TEMPO].round().max(0.0) as usize).min(TEMPO_BPM.len() - 1);
            (true, self.free_beats, TEMPO_BPM[i], 4.0)
        } else {
            let b = tr.beats.unwrap_or(self.last_end.unwrap_or(0.0));
            (tr.playing, b, tr.bpm(), tr.bar_beats())
        };
        let per_sample = bpm / 60.0 / self.sr as f64;
        let b1 = b0 + n as f64 * per_sample;
        let sig = sig_of(values) ^ (bar.to_bits()).rotate_left(7);
        let jumped = match self.last_end {
            Some(e) => (b0 - e).abs() > 1e-3,
            None => false,
        };
        if !playing || jumped || sig != self.sig {
            self.all_off(0);
            self.sig = sig;
            self.last_step = [None; ALL_LANES];
        }
        if !playing {
            self.last_end = None;
            self.free_beats = 0.0;
            self.finish();
            self.publish(values, None, false);
            return;
        }
        self.last_end = Some(b1);
        if free {
            self.free_beats = b1;
        }
        let (root, held) = self.held_now(follow);
        let cfg = Cfg::new(values, bar, root, held);
        let hold = values[HOLD] >= 0.5;
        self.was_hold = hold;
        if hold {
            // Frozen: what sounds goes on, nothing new starts.
            self.finish();
            self.publish(values, Some((b0, &cfg)), true);
            return;
        }
        let hum = (values[HUMANIZE] / 100.0).clamp(0.0, 1.0) as f64;
        let mut sc = Scratch::default();
        for l in 0..ALL_LANES {
            let ln = cfg.lanes[l];
            if !ln.on {
                continue;
            }
            let mut k = (b0 / ln.step - 1e-9).ceil();
            loop {
                let t = k * ln.step;
                if t >= b1 {
                    break;
                }
                let idx = k as i64;
                k += 1.0;
                if t < b0 - 1e-9 || self.last_step[l].is_some_and(|d| idx <= d) {
                    continue;
                }
                self.last_step[l] = Some(idx);
                let Some(hit) = gen::step(&cfg, l, t, &mut sc) else {
                    continue;
                };
                for v in 0..hit.n {
                    let key = hit.keys[v];
                    // Pure: the same notes whatever the block size.
                    let j = ((t * 960.0).round() as u64) << 6 | (l as u64) << 3 | v as u64;
                    let ju = unit(cfg.seed ^ 0x5eed, j) as f64;
                    let jv = unit(cfg.seed ^ 0x0e1, j) as f64 - 0.5;
                    // Up to 30 ms late, chords spread a little more.
                    let delay = hum * (0.030 * ju + 0.008 * v as f64) * bpm / 60.0;
                    let on_at = t + delay;
                    let off_at = (t + hit.len).max(on_at + 0.02);
                    let vel = (hit.vel as f64 * (1.0 + 0.3 * hum * jv)) as f32;
                    // An off still waiting for the same key comes first.
                    for p in self.pending[..self.npend].iter_mut() {
                        if !p.on && p.ch == ln.ch && p.key == key && p.at > on_at {
                            p.at = on_at;
                        }
                    }
                    if self.npend + 2 <= PENDING {
                        self.push(Pend {
                            at: on_at,
                            ch: ln.ch,
                            key,
                            on: true,
                            vel,
                        });
                        self.push(Pend {
                            at: off_at,
                            ch: ln.ch,
                            key,
                            on: false,
                            vel: 0.0,
                        });
                    }
                }
            }
        }
        // What falls in this block, in time order (an off before an on).
        let mut due = [(0u32, 0u8, 0u8, false, 0.0f32); 64];
        loop {
            let mut nd = 0;
            let mut i = 0;
            while i < self.npend && nd < due.len() {
                let p = self.pending[i];
                if p.at < b1 {
                    let off = (((p.at - b0) / per_sample).max(0.0) as usize).min(n.max(1) - 1);
                    due[nd] = (off as u32, p.ch, p.key, p.on, p.vel);
                    nd += 1;
                    self.npend -= 1;
                    self.pending[i] = self.pending[self.npend];
                } else {
                    i += 1;
                }
            }
            if nd == 0 {
                break;
            }
            sort_events(&mut due[..nd], |d| (d.0, d.3));
            for d in &due[..nd] {
                self.emit(d.0, d.1, d.2, d.3, d.4);
            }
            if nd < due.len() {
                break;
            }
        }
        self.finish();
        self.publish(values, Some((b0, &cfg)), false);
    }

    fn finish(&mut self) {
        sort_events(&mut self.out, |n| n.offset);
    }

    pub fn sounding(&self) -> bool {
        self.sounding.iter().any(|s| *s != 0)
    }

    /// The editor's picture: the notes around now, worked out by the
    /// composer (a few times a second, or when something changes).
    fn publish(&mut self, values: &[f32], at: Option<(f64, &Cfg)>, hold: bool) {
        let sc = &self.shared.scope;
        if sc.len() < scope::END {
            return;
        }
        let Some((now, cfg)) = at else {
            if sc[scope::RUN].get() != 0.0 || self.view_at.is_some() {
                sc[scope::RUN].set(0.0);
                sc[scope::COUNT].set(0.0);
                sc[scope::NOW].set(0.0);
                self.view_at = None;
            }
            return;
        };
        let quarter = (now * 8.0).floor() as u64;
        let key = (
            quarter,
            sig_of(values) ^ cfg.scale.root as u64 ^ (cfg.held.n as u64) << 40,
        );
        sc[scope::NOW].set(now as f32);
        sc[scope::RUN].set(if hold { 2.0 } else { 1.0 });
        if self.view_at == Some(key) && self.publish_left > 0 {
            self.publish_left -= 1;
            return;
        }
        self.view_at = Some(key);
        self.publish_left = 4;
        sc[scope::VIEW_NOW].set(now as f32);
        sc[scope::BAR].set(cfg.bar as f32);
        sc[scope::CYCLE].set(cfg.cycle as f32);
        sc[scope::CYCLE_N].set(((now / cfg.cycle).floor()) as f32);
        sc[scope::ROOT].set(cfg.scale.root as f32);
        sc[scope::HELD].set(cfg.held.n as f32);
        sc[scope::SEED].set(values[SEED]);
        let span = VIEW_BARS * cfg.bar;
        let mut count = 0;
        let mut scr = Scratch::default();
        'lanes: for l in 0..ALL_LANES {
            let ln = cfg.lanes[l];
            // The drums are keys of a kit, not notes of the key: not drawn.
            if !ln.on || l == DRUMS {
                continue;
            }
            // Steps that may still sound in the view (long notes start early).
            let back = if l == FANFARE {
                16.0
            } else {
                2.0 * ln.step * 4.0
            };
            let first = ((now - span - back) / ln.step).floor().max(0.0);
            let mut k = first;
            loop {
                let t = k * ln.step;
                if t > now + span {
                    break;
                }
                k += 1.0;
                if let Some(hit) = gen::step(cfg, l, t, &mut scr) {
                    if t + hit.len < now - span {
                        continue;
                    }
                    for v in 0..hit.n {
                        if count >= scope::NOTE_MAX {
                            break 'lanes;
                        }
                        let b = scope::NOTES + 4 * count;
                        sc[b].set(l as f32);
                        sc[b + 1].set(hit.keys[v] as f32);
                        sc[b + 2].set((t - now) as f32);
                        sc[b + 3].set((t + hit.len - now) as f32);
                        count += 1;
                    }
                }
            }
        }
        sc[scope::COUNT].set(count as f32);
    }
}

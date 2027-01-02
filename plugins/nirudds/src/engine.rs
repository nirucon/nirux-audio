//! The engine: MIDI to the sixteen parts, the parts to the main mix, their
//! own outputs and the sends, the ATMOS bed, the master section, and what
//! the editor shows (the scope slots).
use crate::atmos::Atmos;
use crate::fx::{Macro, Master};
use crate::loader::{self, Hand, RomRef, SLOTS, TRASH};
use crate::params::*;
use crate::part::{Part, Setup};
use crate::voices::COUNT;
use niruaudio::plugin::{AuxBus, Note, NoteKind, Transport};
use niruaudio::shared::Shared;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// Samples rendered at a time (notes land on their own sample).
pub const CHUNK: usize = 128;

/// The editor's view of the engine (`Shared::scope`).
pub mod scope {
    use crate::params::PARTS;
    /// Per part: peak (linear), voices sounding, notes played (a counter
    /// that wraps), ROM state (0 none, 1 loading, 2 ready, 3 failed).
    pub const PART: usize = 0;
    pub const P_STRIDE: usize = 4;
    pub const P_PEAK: usize = 0;
    pub const P_VOICES: usize = 1;
    pub const P_NOTES: usize = 2;
    pub const P_ROM: usize = 3;
    pub const MASTER_L: usize = PART + PARTS * P_STRIDE;
    pub const MASTER_R: usize = MASTER_L + 1;
    pub const REVERB: usize = MASTER_L + 2;
    pub const REDUCTION: usize = MASTER_L + 3;
    /// The last note played anywhere (key, then part), for the LCD.
    pub const LAST_KEY: usize = MASTER_L + 4;
    pub const LAST_PART: usize = MASTER_L + 5;
    /// The editor's page, and the voice picker (0 closed, 1 the voice,
    /// 2 the layer of the selected part).
    pub const PAGE: usize = MASTER_L + 6;
    pub const PICKER: usize = MASTER_L + 7;
    /// The output level, smoothed (the scene's torches).
    pub const LEVEL: usize = MASTER_L + 8;
    pub const END: usize = MASTER_L + 9;

    pub const fn part(p: usize, row: usize) -> usize {
        PART + p * P_STRIDE + row
    }
}

#[inline]
pub fn sset(s: &Shared, i: usize, v: f32) {
    if let Some(a) = s.scope.get(i) {
        a.set(v);
    }
}
#[inline]
pub fn sget(s: &Shared, i: usize) -> f32 {
    s.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

pub struct Engine {
    sr: f32,
    pub shared: Arc<Shared>,
    pub hand: Arc<Hand>,
    pub parts: Vec<Part>,
    pub master: Master,
    atmos: Atmos,
    pub roms: Box<[RomRef]>,
    keep: [RomRef; TRASH],
    eff: Vec<f32>,
    setups: [Setup; PARTS],
    ml: Vec<f32>,
    mr: Vec<f32>,
    sends: [Vec<f32>; 6],
    peaks: [f32; PARTS],
    master_peak: [f32; 2],
    quiet: usize,
    level: f32,
    want_now: [u64; loader::WORDS],
}

fn midi_vel(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

impl Engine {
    pub fn new(sr: f32, shared: Arc<Shared>, hand: Arc<Hand>) -> Engine {
        Engine {
            sr,
            shared,
            hand,
            parts: (0..PARTS).map(|p| Part::new(p, sr, CHUNK)).collect(),
            master: Master::new(sr),
            atmos: Atmos::new(sr, CHUNK),
            roms: vec![None; SLOTS].into_boxed_slice(),
            keep: Default::default(),
            eff: vec![0.0; PARAM_COUNT],
            setups: [Setup::default(); PARTS],
            ml: vec![0.0; CHUNK],
            mr: vec![0.0; CHUNK],
            sends: std::array::from_fn(|_| vec![0.0; CHUNK]),
            peaks: [0.0; PARTS],
            master_peak: [0.0; 2],
            quiet: usize::MAX / 2,
            level: 0.0,
            want_now: [0; loader::WORDS],
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    pub fn reset(&mut self) {
        for p in self.parts.iter_mut() {
            p.reset();
        }
        self.master.reset();
        self.atmos.reset();
        self.quiet = usize::MAX / 2;
    }

    pub fn idle(&self) -> bool {
        self.parts.iter().all(|p| !p.busy())
            && self.atmos.idle()
            && self.quiet > self.sr as usize * 2
    }

    pub fn tail_s(&self) -> f32 {
        let rel = crate::bank::VOICES
            .iter()
            .map(|v| v.r)
            .fold(0.0f32, f32::max)
            * 0.001
            * 8.0;
        self.master.tail_s(&self.eff) + rel.min(8.0)
    }

    /// The parts that hear a message on `channel`.
    fn routes(&self, channel: u8) -> [bool; PARTS] {
        let mut out = [false; PARTS];
        let mode = self.eff[MIDI_MODE] as usize;
        match mode {
            MIDI_KEYBOARD => {
                for (p, o) in out.iter_mut().enumerate() {
                    *o = self.eff[pp(p, P_KBD)] >= 0.5;
                }
            }
            MIDI_SELECTED => {
                out[(self.eff[SELECTED] as usize).min(PARTS - 1)] = true;
            }
            _ => {
                for (p, o) in out.iter_mut().enumerate() {
                    let c = self.eff[pp(p, P_CHANNEL)].round() as usize;
                    *o = c != 0 && c - 1 == channel as usize;
                }
            }
        }
        out
    }

    fn note(&mut self, n: &Note) {
        let routes = self.routes(n.channel);
        match n.kind {
            NoteKind::AllOff { sound } => {
                for p in self.parts.iter_mut() {
                    p.all_off(sound);
                }
                return;
            }
            NoteKind::Program(prog) => {
                let v = (prog as usize).min(COUNT - 1);
                for (p, on) in routes.iter().enumerate() {
                    if *on {
                        let id = pp(p, P_VOICE);
                        self.eff[id] = v as f32;
                        self.shared.set_from_audio(id, v as f32);
                        self.setups[p].voice = v;
                    }
                }
                return;
            }
            _ => {}
        }
        for (p, on) in routes.iter().enumerate() {
            if !*on {
                continue;
            }
            let s = self.setups[p];
            let part = &mut self.parts[p];
            match n.kind {
                NoteKind::On { key, velocity } => {
                    if velocity <= 0.0 {
                        part.note_off(key, &s, &self.roms);
                    } else {
                        part.note_on(key, midi_vel(velocity), &s, &self.roms);
                        sset(&self.shared, scope::LAST_KEY, key as f32);
                        sset(&self.shared, scope::LAST_PART, p as f32);
                    }
                }
                NoteKind::Off { key, .. } => part.note_off(key, &s, &self.roms),
                NoteKind::Choke { key } => {
                    for v in part.voices.iter_mut() {
                        if v.active() && v.key == key {
                            v.kill();
                        }
                    }
                }
                NoteKind::Bend(b) => part.midi.bend = b.clamp(-1.0, 1.0),
                NoteKind::Pressure(x) => part.midi.pressure = x.clamp(0.0, 1.0),
                NoteKind::Cc(cc, v) => match cc {
                    1 => part.midi.wheel = v,
                    7 => part.midi.volume = v * v,
                    10 => part.midi.pan = v * 2.0 - 1.0,
                    11 => part.midi.expression = v * v,
                    64 => part.sustain(v >= 0.5),
                    91 => part.midi.rev = v * 2.0,
                    93 => part.midi.cho = v * 2.0,
                    _ => {}
                },
                _ => {}
            }
        }
    }

    fn swap_in(&mut self) {
        let parts = &mut self.parts;
        let roms = &mut self.roms;
        self.hand.poll(&mut self.keep, |slot, new| {
            if roms[slot].is_some() {
                for p in parts.iter_mut() {
                    p.drop_slot(slot);
                }
            }
            std::mem::replace(&mut roms[slot], new)
        });
    }

    pub fn process(
        &mut self,
        values: &[f32],
        transport: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        let _guard = niruaudio::dsp::DenormalGuard::new();
        let n = l.len().min(r.len());
        self.eff.copy_from_slice(&values[..PARAM_COUNT]);
        let want = loader::wanted(&self.eff);
        self.hand.want.store(&want);
        self.want_now = want;
        // Rendering faster than real time: first wait until the loader
        // has made every voice the parts play (and their own samples), so
        // the first block already sounds.
        if transport.offline && self.hand.served.load(Ordering::Acquire) {
            let hand = self.hand.clone();
            let shared = self.shared.clone();
            niruaudio::settle::wait(|| {
                self.swap_in();
                let strings_ok = hand.settled.is(shared.strings_gen.load(Ordering::Acquire));
                let voices_ok = (0..SLOTS).all(|s| {
                    !loader::has(&want, s) || self.roms[s].is_some() || hand.failed.has(s)
                });
                (strings_ok && voices_ok) || hand.stop.load(Ordering::Acquire)
            });
        }
        self.swap_in();
        let mac = Macro::read(&self.eff);
        for p in 0..PARTS {
            self.setups[p] = Setup::read(&self.eff, p, mac.darkness, mac.motion, mac.age);
        }
        let send_rev = mac.send_gain();
        let send_dly = 0.5 + mac.space * 1.25;
        let atmos_send = self.eff[ATMOS_SEND] * 0.01;
        let freeze = self.eff[REV_FREEZE] >= 0.5;

        let mut ev = 0;
        let mut pos = 0;
        while pos < n {
            while ev < notes.len() && (notes[ev].offset as usize) <= pos {
                let note = notes[ev];
                self.note(&note);
                ev += 1;
            }
            let mut end = (pos + CHUNK).min(n);
            if ev < notes.len() {
                end = end.min((notes[ev].offset as usize).max(pos + 1));
            }
            let len = end - pos;
            self.ml[..len].fill(0.0);
            self.mr[..len].fill(0.0);
            for s in self.sends.iter_mut() {
                s[..len].fill(0.0);
            }
            let mut any = false;
            for p in 0..PARTS {
                let s = self.setups[p];
                let part = &mut self.parts[p];
                let busy = part.busy();
                if busy {
                    part.render(len, &s, &self.roms);
                }
                let out_aux = aux.get_mut(p);
                if !busy || !part.sounding {
                    if let Some((al, ar)) = out_aux {
                        if al.len() >= end && ar.len() >= end {
                            al[pos..end].fill(0.0);
                            ar[pos..end].fill(0.0);
                        }
                    }
                    continue;
                }
                any = true;
                self.peaks[p] = self.peaks[p].max(part.peak);
                let (pl, pr) = (&part.out_l[..len], &part.out_r[..len]);
                if let Some((al, ar)) = out_aux {
                    if al.len() >= end && ar.len() >= end {
                        al[pos..end].copy_from_slice(pl);
                        ar[pos..end].copy_from_slice(pr);
                    }
                }
                if self.eff[pp(p, P_MAIN)] >= 0.5 {
                    for i in 0..len {
                        self.ml[i] += pl[i];
                        self.mr[i] += pr[i];
                    }
                }
                let g = [
                    self.eff[pp(p, P_REV)] * 0.01 * send_rev * part.midi.rev,
                    self.eff[pp(p, P_CHO)] * 0.01 * part.midi.cho,
                    self.eff[pp(p, P_DLY)] * 0.01 * send_dly,
                ];
                for (k, gk) in g.iter().enumerate() {
                    if *gk > 0.0 {
                        let (a, b) = self.sends.split_at_mut(2 * k + 1);
                        let sl = &mut a[2 * k];
                        let sr = &mut b[0];
                        for i in 0..len {
                            sl[i] += pl[i] * gk;
                            sr[i] += pr[i] * gk;
                        }
                    }
                }
            }
            // The ATMOS bed.
            if self.eff[ATMOS_KIND] >= 0.5 || !self.atmos.idle() {
                self.atmos.render(&self.eff, len);
                any = true;
                for i in 0..len {
                    self.ml[i] += self.atmos.l[i];
                    self.mr[i] += self.atmos.r[i];
                    self.sends[0][i] += self.atmos.l[i] * atmos_send * send_rev;
                    self.sends[1][i] += self.atmos.r[i] * atmos_send * send_rev;
                }
            }
            let (ol, or) = (&mut l[pos..end], &mut r[pos..end]);
            if any || freeze || self.quiet < self.sr as usize * 2 {
                let [rl, rr, cl, cr, dl, dr] = &mut self.sends;
                let (ml, mr) = (&mut self.ml[..len], &mut self.mr[..len]);
                self.master.process(
                    &self.eff,
                    &mac,
                    transport,
                    ml,
                    mr,
                    (&mut rl[..len], &mut rr[..len]),
                    (&mut cl[..len], &mut cr[..len]),
                    (&mut dl[..len], &mut dr[..len]),
                );
                let mut pk = 0.0f32;
                for i in 0..len {
                    ol[i] = ml[i];
                    or[i] = mr[i];
                    pk = pk.max(ml[i].abs()).max(mr[i].abs());
                }
                self.master_peak[0] =
                    self.master_peak[0].max(ol.iter().fold(0.0, |m, x| m.max(x.abs())));
                self.master_peak[1] =
                    self.master_peak[1].max(or.iter().fold(0.0, |m, x| m.max(x.abs())));
                if any || pk > 1e-6 {
                    self.quiet = 0;
                } else {
                    self.quiet += len;
                }
            } else {
                // Nothing plays and the tails have ended: silence, and no
                // work.
                ol.fill(0.0);
                or.fill(0.0);
                self.quiet = self.quiet.saturating_add(len);
            }
            pos = end;
        }
        self.publish();
    }

    fn publish(&mut self) {
        let sh = &self.shared;
        for p in 0..PARTS {
            let i = scope::part(p, 0);
            if let Some(a) = sh.scope.get(i + scope::P_PEAK) {
                niruaudio::shared::Meters::raise_peak(a, self.peaks[p]);
            }
            self.peaks[p] = 0.0;
            let part = &self.parts[p];
            sset(sh, i + scope::P_VOICES, part.active_voices() as f32);
            sset(
                sh,
                i + scope::P_NOTES,
                (part.notes_played % 1_000_000) as f32,
            );
            let slot = crate::part::slot_of(self.setups[p].voice, p);
            let st = if !loader::has(&self.want_now, slot) {
                0.0
            } else if self.roms[slot].is_some() {
                2.0
            } else if self.hand.failed.has(slot) {
                3.0
            } else if slot >= crate::voices::USER_SAMPLE {
                0.0
            } else {
                1.0
            };
            sset(sh, i + scope::P_ROM, st);
        }
        if let Some(a) = sh.scope.get(scope::MASTER_L) {
            niruaudio::shared::Meters::raise_peak(a, self.master_peak[0]);
        }
        if let Some(a) = sh.scope.get(scope::MASTER_R) {
            niruaudio::shared::Meters::raise_peak(a, self.master_peak[1]);
        }
        let pk = self.master_peak[0].max(self.master_peak[1]);
        self.level = if pk > self.level {
            pk
        } else {
            self.level * 0.92
        };
        sset(sh, scope::LEVEL, self.level);
        self.master_peak = [0.0; 2];
        sset(sh, scope::REVERB, self.master.rev_level);
        sset(sh, scope::REDUCTION, self.master.reduction_db);
    }
}

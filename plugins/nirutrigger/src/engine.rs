//! The real-time engine: the detector and the voices of `detect` and
//! `voice` in streaming form, a look-ahead delay on the original, the
//! duck, the room, and what the editor draws.
//!
//! Time: the engine counts samples from its last reset. The detector hears
//! input sample `n` at once; the output plays it `look` samples later. A
//! hit found at input time `t` is played at output time `t + look`, so its
//! sample lines up with the delayed original whenever the hit is confirmed
//! in time (the look-ahead covers the wait; else it plays a little late).
use crate::classify::{Classifier, WORDS};
use crate::detect::{lin_db, DetectSettings, Detector, Hit, Wait};
use crate::features::DIMS;
use crate::loader::{Hand, TRASH};
use crate::params::*;
use crate::samples::SampleSet;
use crate::slot::{mix_gains, Mode, Out, Slot, SLOTS};
use crate::voice::{Bank, Bus, Duck, Room, Strike, What, DUCK_MARGIN_MS};
use niruaudio::plugin::AuxBus;
use niruaudio::shared::Shared;
use std::sync::Arc;

/// What the engine shows the editor (`Shared::scope` slots).
pub mod scope {
    /// The current page (the editor's tabs).
    pub const PAGE: usize = 0;
    /// The selected slot.
    pub const SELECTED: usize = 1;
    /// The history's columns written so far.
    pub const POS: usize = 2;
    /// Samples per column.
    pub const COL_LEN: usize = 3;
    pub const SR: usize = 4;
    /// The latency (ms) and flags: 1 a sidechain is fed, 2 SPLIT live is
    /// late (the look-ahead is under 30 ms).
    pub const LATENCY_MS: usize = 5;
    pub const FLAGS: usize = 6;
    /// An audition request from the editor: slot + 1 (0 none).
    pub const AUDITION: usize = 7;
    /// LEARN is armed (editor state).
    pub const LEARN: usize = 8;
    /// The output's peak (linear), for the meter.
    pub const OUT_PEAK: usize = 9;
    /// Each slot's last trigger (the column counter then).
    pub const LIGHT: usize = 10;
    /// The waveform: per column, the input's peak (linear), and the
    /// threshold in force.
    pub const COLS: usize = 360;
    pub const WAVE: usize = LIGHT + super::SLOTS;
    pub const THR: usize = WAVE + COLS;
    /// The hit history: `HIT_N` hits of `HIT_F` values, the newest at
    /// `HIT_COUNT - 1` (mod `HIT_N`).
    pub const HIT_N: usize = 64;
    pub const HIT_F: usize = 5 + super::DIMS;
    pub const HIT_COUNT: usize = THR + COLS;
    pub const HITS: usize = HIT_COUNT + 1;
    /// A hit's fields: its column (absolute, fractional), class + 1 (0
    /// none), velocity, confidence, peak (dB), then the feature vector.
    pub const H_COL: usize = 0;
    pub const H_CLASS: usize = 1;
    pub const H_VEL: usize = 2;
    pub const H_CONF: usize = 3;
    pub const H_PEAK: usize = 4;
    pub const H_VEC: usize = 5;
    pub const END: usize = HITS + HIT_N * HIT_F;
}

pub fn sget(s: &Shared, i: usize) -> f32 {
    s.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

pub fn sset(s: &Shared, i: usize, v: f32) {
    if let Some(a) = s.scope.get(i) {
        a.set(v);
    }
}

/// The history's span (seconds).
pub const HISTORY_S: f32 = 4.0;
/// Live hits are confirmed this much before the look-ahead runs out
/// (ms): a sample's own onset sits about 1 ms into it.
const LEAD_MS: f32 = 1.5;

pub struct Engine {
    sr: f32,
    look: usize,
    look_choice: usize,
    det: Detector,
    det_s: DetectSettings,
    det_wait: Wait,
    delay: [Vec<f32>; 2],
    dmask: usize,
    n: u64,
    slots: [Slot; SLOTS],
    what: [Option<What>; SLOTS],
    banks: [Bank; SLOTS],
    buses: [Bus; SLOTS],
    targets: [[f32; 4]; SLOTS],
    sets: [Option<Arc<SampleSet>>; SLOTS],
    prev: [Option<Arc<SampleSet>>; SLOTS],
    keep: [Option<Arc<SampleSet>>; TRASH],
    hand: Arc<Hand>,
    duck: Duck,
    duck_state: f32,
    room: Room,
    split: bool,
    classifier: Classifier,
    data_gen: u64,
    words: [u32; WORDS],
    g_orig: f32,
    g_slots: f32,
    g_out: f32,
    smooth: f32,
    // The editor's history.
    col_len: u32,
    col_fill: u32,
    col_peak: f32,
    cols: u64,
    hits_written: u64,
    out_peak: f32,
    /// Samples the room rings on after its last send.
    room_hold: u32,
    shared: Option<Arc<Shared>>,
    /// PHASE ALIGN's scratch (reserved here, never grown).
    align: [Vec<f32>; 3],
}

impl Engine {
    /// An engine at `sr` with look-ahead choice `look_choice`.
    pub fn new(sr: f32, look_choice: usize, hand: Arc<Hand>, shared: Option<Arc<Shared>>) -> Self {
        let sr = sr.max(8000.0);
        let look_choice = look_choice.min(LOOKAHEADS.len() - 1);
        let look = (LOOKAHEAD_MS[look_choice] * 0.001 * sr).round() as usize;
        // Room for the longest look-ahead, so a change never allocates.
        // Room for the longest look-ahead plus what PHASE ALIGN looks back
        // at (it runs when a hit is confirmed, 25 ms or more after it).
        let dlen = (((LOOKAHEAD_MS[LOOKAHEADS.len() - 1] + 40.0) * 0.001 * sr) as usize + 2)
            .next_power_of_two();
        let scratch = crate::render::align_scratch_len(sr);
        let det_s = DetectSettings::default();
        let col_len = ((HISTORY_S * sr) / scope::COLS as f32).max(1.0) as u32;
        let mut e = Engine {
            sr,
            look,
            look_choice,
            det: Detector::new(sr, &det_s, Wait::Full),
            det_s,
            det_wait: Wait::Full,
            delay: [vec![0.0; dlen], vec![0.0; dlen]],
            dmask: dlen - 1,
            n: 0,
            slots: Default::default(),
            what: [None; SLOTS],
            banks: std::array::from_fn(|i| Bank::new(i as u32 + 1)),
            buses: std::array::from_fn(|_| Bus::new(sr)),
            targets: [[0.0; 4]; SLOTS],
            sets: Default::default(),
            prev: Default::default(),
            keep: Default::default(),
            hand,
            duck: Duck::default(),
            duck_state: 1.0,
            room: Room::new(sr),
            split: false,
            classifier: Classifier::new(),
            data_gen: u64::MAX,
            words: [0; WORDS],
            g_orig: 1.0,
            g_slots: 1.0,
            g_out: 1.0,
            smooth: niruaudio::dsp::time_coef(sr, 15.0),
            col_len,
            col_fill: 0,
            col_peak: 0.0,
            cols: 0,
            hits_written: 0,
            out_peak: 0.0,
            room_hold: 0,
            shared,
            align: [
                Vec::with_capacity(scratch),
                Vec::with_capacity(scratch),
                Vec::with_capacity(scratch),
            ],
        };
        e.det_wait = e.wanted_wait(false);
        e.det = Detector::new(sr, &e.det_s, e.det_wait);
        if let Some(s) = &e.shared {
            sset(s, scope::COL_LEN, col_len as f32);
            sset(s, scope::SR, sr);
            sset(s, scope::LATENCY_MS, LOOKAHEAD_MS[look_choice]);
        }
        e
    }

    pub fn latency(&self) -> usize {
        self.look
    }

    pub fn look_choice(&self) -> usize {
        self.look_choice
    }

    pub fn hand(&self) -> &Arc<Hand> {
        &self.hand
    }

    /// The sample set slot `s` plays (tests).
    pub fn set_of(&self, s: usize) -> Option<&Arc<SampleSet>> {
        self.sets.get(s).and_then(|x| x.as_ref())
    }

    /// Put a sample set in place directly (tests and the DAW, no loader).
    pub fn put_set(&mut self, s: usize, set: Option<Arc<SampleSet>>) {
        if s < SLOTS {
            if let Some(old) = std::mem::replace(&mut self.sets[s], set) {
                self.hand.keep_one(&mut self.keep, old);
            }
        }
    }

    fn wanted_wait(&self, split: bool) -> Wait {
        // SPLIT, and the 30 ms look-ahead always: hits with their full
        // features (the class, TOM TONE's pitch, PHASE ALIGN).
        if split || self.look_choice == LOOKAHEADS.len() - 1 {
            Wait::Full
        } else {
            let lead = (LEAD_MS * 0.001 * self.sr) as usize;
            Wait::Max(self.look.saturating_sub(lead))
        }
    }

    pub fn reset(&mut self) {
        self.det.reset();
        for d in self.delay.iter_mut() {
            d.iter_mut().for_each(|v| *v = 0.0);
        }
        self.n = 0;
        for b in self.banks.iter_mut() {
            b.reset();
        }
        for b in self.buses.iter_mut() {
            b.reset();
        }
        self.duck.reset();
        self.duck_state = 1.0;
        self.room.reset();
        self.room_hold = 0;
        self.col_fill = 0;
        self.col_peak = 0.0;
    }

    /// Whether any voice or the room still sounds.
    pub fn busy(&self) -> bool {
        self.banks.iter().any(|b| b.busy()) || self.room_hold > 0
    }

    fn read_settings(&mut self, v: &[f32]) {
        let split = v[SPLIT] >= 0.5;
        let ds = detect_settings(v);
        let wait = self.wanted_wait(split);
        if ds != self.det_s || wait != self.det_wait {
            self.det.set(&ds, wait);
            self.det_s = ds;
            self.det_wait = wait;
        }
        self.split = split;
        for i in 0..SLOTS {
            slot_into(v, i, split, &mut self.slots[i]);
            let src = v[sp(i, S_SOURCE)].max(0.0) as usize;
            self.what[i] = if src == SRC_SAMPLE {
                self.sets[i].as_ref().map(|_| What::Samples)
            } else {
                synth_of(src).map(What::Synth)
            };
            self.targets[i] = Bus::targets(&self.slots[i]);
        }
        self.room.set_size(v[ROOM_SIZE] * 0.01);
        self.classifier.min_confidence = v[CONFIDENCE] * 0.01;
    }

    fn read_classes(&mut self, shared: &Shared) {
        let g = shared.data_gen.load(std::sync::atomic::Ordering::Acquire);
        if g == self.data_gen {
            return;
        }
        self.data_gen = g;
        for (i, w) in self.words.iter_mut().enumerate() {
            *w = shared.data_get(i);
        }
        let conf = self.classifier.min_confidence;
        self.classifier = Classifier::from_words(&self.words).unwrap_or_default();
        self.classifier.min_confidence = conf;
    }

    fn take_sets(&mut self) {
        let sr = self.sr;
        let hand = self.hand.clone();
        let banks = &mut self.banks;
        let sets = &mut self.sets;
        let prev = &mut self.prev;
        let keep = &mut self.keep;
        hand.poll(keep, |s, new| {
            banks[s].swapped(sr);
            std::mem::replace(&mut prev[s], std::mem::replace(&mut sets[s], new))
        });
        for s in 0..SLOTS {
            if self.prev[s].is_some() && !self.banks[s].uses_prev() {
                if let Some(old) = self.prev[s].take() {
                    self.hand.keep_one(&mut self.keep, old);
                }
            }
        }
        self.hand.flush(&mut self.keep);
    }

    /// Process a block in place. `aux` gets the slots routed to their own
    /// outputs (empty when the host has none).
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        values: &[f32],
        shared: Option<&Shared>,
        sidechain: Option<(&[f32], &[f32])>,
        offline: bool,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        let _dn = niruaudio::dsp::DenormalGuard::new();
        if offline && self.hand.served.load(std::sync::atomic::Ordering::Acquire) {
            if let Some(sh) = shared {
                let gen = sh.strings_gen.load(std::sync::atomic::Ordering::Acquire);
                let h = self.hand.clone();
                niruaudio::settle::wait(|| h.settled.is(gen));
            }
        }
        self.take_sets();
        self.read_settings(values);
        if let Some(sh) = shared {
            self.read_classes(sh);
            let a = sget(sh, scope::AUDITION);
            if a >= 0.5 {
                sset(sh, scope::AUDITION, 0.0);
                self.audition((a - 1.0) as usize);
            }
        }
        let key_on = values[KEY_ON] >= 0.5;
        let (go_t, gs_t) = mix_gains(values[MIX] * 0.01);
        let gout_t = crate::detect::db_lin(values[OUTPUT].clamp(-60.0, 24.0));
        let duck_len = ((values[DUCK].clamp(0.1, 50.0) * 0.001 * self.sr) as u32).max(1);
        let margin = (DUCK_MARGIN_MS * 0.001 * self.sr) as f64;
        let any_replace =
            (0..SLOTS).any(|i| self.what[i].is_some() && self.slots[i].mode == Mode::Replace);
        let any_room = (0..SLOTS).any(|i| self.what[i].is_some() && self.slots[i].room > 0.0);
        let n_frames = l.len().min(r.len());
        let k = self.smooth;
        let mut out_peak = 0.0f32;
        for bus in aux.iter_mut() {
            bus.0.iter_mut().for_each(|v| *v = 0.0);
            bus.1.iter_mut().for_each(|v| *v = 0.0);
        }
        for j in 0..n_frames {
            let (xl, xr) = (l[j], r[j]);
            let mono = 0.5 * (xl + xr);
            let key = if key_on {
                sidechain.map(|(a, b)| {
                    0.5 * (a.get(j).copied().unwrap_or(0.0) + b.get(j).copied().unwrap_or(0.0))
                })
            } else {
                None
            };
            if let Some(mut hit) = self.det.push(mono, key) {
                if self.split {
                    let (c, conf) = self.classifier.predict(&hit.features);
                    hit.class = c;
                    hit.confidence = conf;
                }
                self.on_hit(&hit, duck_len, margin, any_replace, shared);
            }
            if let Some(sh) = shared {
                let det = &mut self.det;
                let mut done: [Option<Hit>; 4] = [None; 4];
                let mut nd = 0;
                det.take_completed(|h| {
                    if nd < 4 {
                        done[nd] = Some(h);
                        nd += 1;
                    }
                });
                for h in done.iter().flatten() {
                    self.complete_history(sh, h);
                }
            }
            // The original, delayed by the look-ahead.
            let wi = self.n as usize & self.dmask;
            self.delay[0][wi] = xl;
            self.delay[1][wi] = xr;
            let ri = (self.n as usize + self.dmask + 1 - self.look) & self.dmask;
            let (dl, dr) = (self.delay[0][ri], self.delay[1][ri]);
            let dg = self.duck.tick(self.n);
            self.g_orig += (go_t - self.g_orig) * k;
            self.g_slots += (gs_t - self.g_slots) * k;
            self.g_out += (gout_t - self.g_out) * k;
            let mut ml = 0.0f32;
            let mut mr = 0.0f32;
            let mut send = 0.0f32;
            for i in 0..SLOTS {
                if !self.banks[i].busy() {
                    continue;
                }
                let (vl, vr) = self.banks[i].tick(self.sets[i].as_deref(), self.prev[i].as_deref());
                let (bl, br) = self.buses[i].tick(vl, vr, &self.targets[i]);
                if self.slots[i].out == Out::Own {
                    if let Some(bus) = aux.get_mut(i) {
                        if let (Some(a), Some(b)) = (bus.0.get_mut(j), bus.1.get_mut(j)) {
                            *a = bl;
                            *b = br;
                        }
                    }
                } else {
                    ml += bl;
                    mr += br;
                }
                send += 0.5 * (bl + br) * self.slots[i].room;
            }
            if send != 0.0 {
                self.room_hold = (3.0 * self.sr) as u32;
            }
            let (rl, rr) = if any_room || self.room_hold > 0 {
                self.room_hold = self.room_hold.saturating_sub(1);
                self.room.tick(send)
            } else {
                (0.0, 0.0)
            };
            let ol = self.g_out * (self.g_orig * dl * dg + self.g_slots * (ml + rl));
            let or = self.g_out * (self.g_orig * dr * dg + self.g_slots * (mr + rr));
            l[j] = ol;
            r[j] = or;
            out_peak = out_peak.max(ol.abs()).max(or.abs());
            // The editor's history.
            self.col_peak = self.col_peak.max(mono.abs());
            self.col_fill += 1;
            if self.col_fill >= self.col_len {
                if let Some(sh) = shared {
                    let c = (self.cols % scope::COLS as u64) as usize;
                    sset(sh, scope::WAVE + c, self.col_peak);
                    sset(sh, scope::THR + c, self.det.envelopes().2);
                    self.cols += 1;
                    sset(sh, scope::POS, self.cols as f32);
                }
                self.col_fill = 0;
                self.col_peak = 0.0;
            }
            self.n += 1;
        }
        if let Some(sh) = shared {
            self.out_peak = out_peak.max(self.out_peak * 0.7);
            sset(sh, scope::OUT_PEAK, self.out_peak);
            let mut flags = 0u32;
            if sidechain.is_some() {
                flags |= 1;
            }
            if self.split && self.look_choice < LOOKAHEADS.len() - 1 {
                flags |= 2;
            }
            sset(sh, scope::FLAGS, flags as f32);
        }
    }

    fn on_hit(
        &mut self,
        hit: &Hit,
        duck_len: u32,
        margin: f64,
        any_replace: bool,
        shared: Option<&Shared>,
    ) {
        let onset = hit.pos + self.look as f64;
        let strike = Strike {
            onset,
            velocity: hit.velocity,
            pitch_hz: hit.features.pitch,
            nudge: 0.0,
        };
        let mut replaced = false;
        // PHASE ALIGN live needs the original some 23 ms past the onset
        // before the voice starts: the 30 ms look-ahead (hits confirmed
        // with full features) has it.
        let can_align = self.det_wait == Wait::Full && self.look >= self.align_need();
        for i in 0..SLOTS {
            let Some(what) = self.what[i] else { continue };
            if !self.slots[i].accepts(hit) {
                continue;
            }
            if self.slots[i].mode == Mode::Replace {
                replaced = true;
            }
            let mut st = strike;
            if can_align && self.slots[i].phase_align {
                st.nudge = self.live_nudge(i, &st);
            }
            self.banks[i].start_with(
                &self.slots[i],
                what,
                self.sets[i].as_deref(),
                &st,
                self.n,
                self.sr,
                false,
            );
            if let Some(sh) = shared {
                sset(sh, scope::LIGHT + i, self.cols as f32 + 1.0);
            }
        }
        if any_replace {
            let t = if replaced { 0.0 } else { 1.0 };
            if t != self.duck_state {
                self.duck.push(onset, t, duck_len, margin);
                self.duck_state = t;
            }
        } else if self.duck_state != 1.0 {
            self.duck.push(onset, 1.0, duck_len, margin);
            self.duck_state = 1.0;
        }
        if let Some(sh) = shared {
            self.write_history(sh, hit);
        }
    }

    /// The look-ahead PHASE ALIGN needs (samples).
    fn align_need(&self) -> usize {
        use crate::render::{ALIGN_MS, ALIGN_SEARCH_MS};
        (((ALIGN_MS + ALIGN_SEARCH_MS) * 0.001 + 0.003) * self.sr) as usize
    }

    /// PHASE ALIGN for slot `i` live: the probe against the delayed
    /// original, on the output's time line (the original at `m` is the
    /// input at `m - look`).
    fn live_nudge(&mut self, i: usize, st: &Strike) -> f64 {
        let (look, mask, written) = (self.look as u64, self.dmask as u64, self.n);
        let delay = &self.delay;
        let orig = |m: usize| -> f32 {
            let m = m as u64;
            if m < look || m - look > written {
                return 0.0;
            }
            let k = ((m - look) & mask) as usize;
            0.5 * (delay[0][k] + delay[1][k])
        };
        let [a, b, v] = &mut self.align;
        let Some(what) = self.what[i] else {
            return 0.0;
        };
        let set = match what {
            What::Samples => self.sets[i].as_deref(),
            _ => None,
        };
        crate::render::phase_nudge(
            &self.banks[i],
            &self.slots[i],
            what,
            set,
            st,
            self.n,
            self.sr,
            &orig,
            usize::MAX / 2,
            a,
            b,
            v,
        )
    }

    fn write_history(&mut self, sh: &Shared, hit: &Hit) {
        let k = (self.hits_written % scope::HIT_N as u64) as usize;
        let b = scope::HITS + k * scope::HIT_F;
        let col = hit.pos / self.col_len as f64;
        sset(sh, b + scope::H_COL, col as f32);
        sset(
            sh,
            b + scope::H_CLASS,
            hit.class.map(|c| c as f32 + 1.0).unwrap_or(0.0),
        );
        sset(sh, b + scope::H_VEL, hit.velocity);
        sset(sh, b + scope::H_CONF, hit.confidence);
        sset(sh, b + scope::H_PEAK, lin_db(hit.peak));
        let v = hit.features.vector();
        for (d, x) in v.iter().enumerate().take(DIMS) {
            sset(sh, b + scope::H_VEC + d, *x);
        }
        self.hits_written += 1;
        sset(sh, scope::HIT_COUNT, self.hits_written as f32);
    }

    fn complete_history(&mut self, sh: &Shared, hit: &Hit) {
        let col = (hit.pos / self.col_len as f64) as f32;
        for k in 0..scope::HIT_N {
            let b = scope::HITS + k * scope::HIT_F;
            if sget(sh, b + scope::H_COL).to_bits() == col.to_bits() {
                let v = hit.features.vector();
                for (d, x) in v.iter().enumerate().take(DIMS) {
                    sset(sh, b + scope::H_VEC + d, *x);
                }
                break;
            }
        }
    }

    /// Play slot `s` now (the editor's audition), at velocity 0.85.
    pub fn audition(&mut self, s: usize) {
        if s >= SLOTS {
            return;
        }
        let Some(what) = self.what[s] else { return };
        let strike = Strike {
            onset: self.n as f64 + 0.002 * self.sr as f64,
            velocity: 0.85,
            pitch_hz: 0.0,
            nudge: 0.0,
        };
        self.banks[s].start_with(
            &self.slots[s],
            what,
            self.sets[s].as_deref(),
            &strike,
            self.n,
            self.sr,
            false,
        );
    }
}

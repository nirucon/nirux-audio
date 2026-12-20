//! GHOST: a phantom performer at the MIDI level. The melody's phrases (a
//! run of notes ended by a pause) are remembered; by the Ghost amount
//! some of them come back much later (Ghost Wait), slower, softer, with
//! notes missing, out of tune and sometimes an octave or a scale step
//! down: half forgotten. A ghost that has played may be remembered again
//! and return once more, more worn each time. Everything follows the Seed,
//! and nothing allocates after `new`.

/// Notes a phrase keeps (on and off events).
pub const EV: usize = 128;
/// Phrases remembered.
pub const PHRASES: usize = 6;
/// Replays waiting.
const PENDING: usize = 4;
/// A pause this long ends a phrase (seconds).
pub const GAP_S: f32 = 2.5;
/// A phrase is cut at this length (seconds).
const MAX_S: f32 = 40.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Ev {
    /// Samples from the phrase's start.
    pub t: u32,
    pub key: u8,
    /// 0 for a note off.
    pub vel: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Phrase {
    pub ev: [Ev; EV],
    pub n: usize,
    pub len: u32,
    /// 0: played by hand; 1, 2, ...: a ghost's ghost.
    pub gen: u8,
    pub used: bool,
}

impl Default for Phrase {
    fn default() -> Self {
        Phrase {
            ev: [Ev::default(); EV],
            n: 0,
            len: 0,
            gen: 0,
            used: false,
        }
    }
}

/// A ghost note for the engine: a key, a pitch in semitones (with the
/// drift and transposition) and a velocity (0: off).
#[derive(Clone, Copy, Debug)]
pub struct GhostNote {
    pub offset: u32,
    pub key: u8,
    pub pitch: f32,
    pub vel: f32,
}

pub struct Ghost {
    pub phrases: Box<[Phrase; PHRASES]>,
    next_slot: usize,
    rec: Box<Phrase>,
    rec_on: bool,
    rec_start: u64,
    last_event: u64,
    held: [bool; 128],
    pending: [(u64, usize); PENDING],
    npending: usize,
    // The replay.
    play: Box<Phrase>,
    play_pitch: [f32; EV],
    playing: bool,
    play_start: u64,
    play_idx: usize,
    play_gen: u8,
    pub sounding: [bool; 128],
    rnd: u64,
    /// How many replays so far (for the screen).
    pub count: u32,
}

impl Ghost {
    pub fn new() -> Self {
        Ghost {
            phrases: Box::new([Phrase::default(); PHRASES]),
            next_slot: 0,
            rec: Box::default(),
            rec_on: false,
            rec_start: 0,
            last_event: 0,
            held: [false; 128],
            pending: [(0, 0); PENDING],
            npending: 0,
            play: Box::default(),
            play_pitch: [0.0; EV],
            playing: false,
            play_start: 0,
            play_idx: 0,
            play_gen: 0,
            sounding: [false; 128],
            rnd: 0,
            count: 0,
        }
    }

    pub fn reset(&mut self) {
        for p in self.phrases.iter_mut() {
            p.used = false;
            p.n = 0;
        }
        self.rec.n = 0;
        self.rec_on = false;
        self.held = [false; 128];
        self.npending = 0;
        self.playing = false;
        self.sounding = [false; 128];
        self.rnd = 0;
        self.count = 0;
    }

    /// Stop what is waiting and playing (All Notes Off); the memory stays.
    pub fn hush(&mut self) {
        self.npending = 0;
        self.playing = false;
    }

    fn rand(&mut self, seed: u32) -> f32 {
        self.rnd += 1;
        crate::dsp::unit(seed ^ 0x9e37_79b9, self.rnd)
    }

    /// A played melody note (on: vel > 0) at sample time `now`.
    pub fn record(&mut self, now: u64, key: u8, vel: f32) {
        let k = key as usize & 127;
        if vel > 0.0 {
            if !self.rec_on {
                self.rec_on = true;
                self.rec_start = now;
                self.rec.n = 0;
                self.rec.gen = 0;
            }
            self.held[k] = true;
        } else {
            if !self.held[k] {
                return;
            }
            self.held[k] = false;
        }
        self.last_event = now;
        if self.rec_on && self.rec.n < EV {
            let t = (now - self.rec_start).min(u32::MAX as u64) as u32;
            self.rec.ev[self.rec.n] = Ev { t, key, vel };
            self.rec.n += 1;
        }
    }

    /// A control step: close a phrase after a pause and maybe schedule its
    /// return. `amount` 0..1, `wait` in samples.
    pub fn control(&mut self, now: u64, sr: f32, seed: u32, amount: f32, wait: f32) {
        if !self.rec_on {
            return;
        }
        let any_held = self.held.iter().any(|h| *h);
        let quiet = now.saturating_sub(self.last_event) as f32 > GAP_S * sr;
        let long = now.saturating_sub(self.rec_start) as f32 > MAX_S * sr;
        let full = self.rec.n >= EV - 2;
        if (!any_held && quiet) || long || full {
            self.rec_on = false;
            // Close the notes still held.
            for k in 0..128 {
                if self.held[k] && self.rec.n < EV {
                    let t = (now - self.rec_start) as u32;
                    self.rec.ev[self.rec.n] = Ev {
                        t,
                        key: k as u8,
                        vel: 0.0,
                    };
                    self.rec.n += 1;
                }
                self.held[k] = false;
            }
            let ons = self.rec.ev[..self.rec.n]
                .iter()
                .filter(|e| e.vel > 0.0)
                .count();
            if ons >= 2 {
                self.rec.len = self.rec.ev[..self.rec.n]
                    .iter()
                    .map(|e| e.t)
                    .max()
                    .unwrap_or(0);
                self.rec.used = true;
                let slot = self.next_slot;
                self.phrases[slot] = *self.rec;
                self.next_slot = (slot + 1) % PHRASES;
                self.maybe_schedule(now, sr, seed, slot, amount, wait);
            }
        }
    }

    fn maybe_schedule(
        &mut self,
        now: u64,
        sr: f32,
        seed: u32,
        slot: usize,
        amount: f32,
        wait: f32,
    ) {
        let gen = self.phrases[slot].gen;
        let p = amount.powf(0.8) * if gen == 0 { 1.0 } else { 0.5 };
        if self.rand(seed) < p && self.npending < PENDING {
            let w = wait * (0.7 + 0.6 * self.rand(seed));
            self.pending[self.npending] = (now + w.max(sr) as u64, slot);
            self.npending += 1;
        }
    }

    /// Summon: the latest phrase comes back now (in `delay` samples).
    pub fn summon(&mut self, now: u64, delay: u64) -> bool {
        let latest = (0..PHRASES)
            .map(|k| (self.next_slot + PHRASES - 1 - k) % PHRASES)
            .find(|&s| self.phrases[s].used);
        match latest {
            Some(s) if self.npending < PENDING => {
                self.pending[self.npending] = (now + delay, s);
                self.npending += 1;
                true
            }
            _ => false,
        }
    }

    /// Seconds until the next ghost (None: none waiting).
    pub fn next_in(&self, now: u64, sr: f32) -> Option<f32> {
        self.pending[..self.npending]
            .iter()
            .map(|p| p.0.saturating_sub(now) as f32 / sr)
            .reduce(f32::min)
    }

    pub fn remembered(&self) -> usize {
        self.phrases.iter().filter(|p| p.used).count()
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn generation(&self) -> u8 {
        self.play_gen
    }

    /// Start a replay: the phrase worn by `forget` (0..1) and `drift`
    /// (0..1), its notes snapped to the scale `in_scale` when it steps.
    #[allow(clippy::too_many_arguments)]
    fn begin(
        &mut self,
        now: u64,
        sr: f32,
        seed: u32,
        slot: usize,
        forget: f32,
        drift: f32,
        scale: &niruaudio::music::Scale,
    ) {
        let src = self.phrases[slot];
        let gen = src.gen.saturating_add(1);
        let wear = (forget * (0.6 + 0.4 * gen as f32)).min(1.0);
        let stretch = 1.1 + 0.55 * wear * (0.5 + self.rand(seed));
        let shift = {
            let u = self.rand(seed);
            if u < 0.22 + 0.2 * wear {
                -12
            } else if u < 0.38 + 0.25 * wear {
                -1 // a scale step down
            } else {
                0
            }
        };
        let base_cents = (self.rand(seed) - 0.5) * 2.0 * drift * 45.0;
        let mut out = Phrase {
            gen,
            used: true,
            ..Phrase::default()
        };
        let mut dropped = [false; 128];
        for e in src.ev[..src.n].iter() {
            if out.n >= EV {
                break;
            }
            let k = e.key as usize & 127;
            if e.vel > 0.0 {
                // Notes are lost, more at the edges of the phrase.
                let edge = (e.t as f32 / src.len.max(1) as f32 - 0.5).abs() * 2.0;
                dropped[k] = self.rand(seed) < wear * (0.35 + 0.35 * edge);
                if dropped[k] {
                    continue;
                }
            } else if dropped[k] {
                continue;
            }
            let jitter = (self.rand(seed) - 0.5) * 0.08 * wear * sr;
            let t = (e.t as f32 * stretch + jitter).max(0.0) as u32;
            let mut key = e.key as i32;
            if shift == -12 {
                key -= 12;
            } else if shift == -1 {
                let d = scale.degree(scale.snap(key));
                key = scale.note(d - 1);
            }
            let key = key.clamp(0, 127) as u8;
            let cents = base_cents + (self.rand(seed) - 0.5) * drift * 30.0;
            let vel = if e.vel > 0.0 {
                (e.vel * (0.45 + 0.35 * self.rand(seed)) * (1.0 - 0.15 * gen as f32)).max(0.05)
            } else {
                0.0
            };
            self.play_pitch[out.n] = key as f32 + cents / 100.0;
            out.ev[out.n] = Ev { t, key, vel };
            out.n += 1;
        }
        // In time order (jitter may swap two), offs after ons at a tie.
        let n = out.n;
        for i in 1..n {
            let mut j = i;
            while j > 0 && (out.ev[j - 1].t > out.ev[j].t) {
                out.ev.swap(j - 1, j);
                self.play_pitch.swap(j - 1, j);
                j -= 1;
            }
        }
        out.len = out.ev[..n].iter().map(|e| e.t).max().unwrap_or(0);
        *self.play = out;
        self.playing = n > 0;
        self.play_start = now;
        self.play_idx = 0;
        self.play_gen = gen;
        self.count += 1;
    }

    /// The ghost notes in [now, now + len), in order, given to `out`.
    #[allow(clippy::too_many_arguments)]
    pub fn events(
        &mut self,
        now: u64,
        len: usize,
        sr: f32,
        seed: u32,
        forget: f32,
        drift: f32,
        amount: f32,
        wait: f32,
        scale: &niruaudio::music::Scale,
        out: &mut dyn FnMut(GhostNote),
    ) {
        let end = now + len as u64;
        // A replay that is due starts when the last one is over.
        if !self.playing {
            if let Some(i) = (0..self.npending).find(|&i| self.pending[i].0 < end) {
                let (due, slot) = self.pending[i];
                self.pending[i] = self.pending[self.npending - 1];
                self.npending -= 1;
                self.begin(due.max(now), sr, seed, slot, forget, drift, scale);
            }
        }
        if !self.playing {
            return;
        }
        while self.play_idx < self.play.n {
            let e = self.play.ev[self.play_idx];
            let at = self.play_start + e.t as u64;
            if at >= end {
                break;
            }
            let k = e.key as usize & 127;
            if e.vel > 0.0 {
                self.sounding[k] = true;
            } else if !self.sounding[k] {
                self.play_idx += 1;
                continue;
            } else {
                self.sounding[k] = false;
            }
            out(GhostNote {
                offset: at.saturating_sub(now) as u32,
                key: e.key,
                pitch: self.play_pitch[self.play_idx],
                vel: e.vel,
            });
            self.play_idx += 1;
        }
        if self.play_idx >= self.play.n {
            self.playing = false;
            for (k, s) in self.sounding.iter_mut().enumerate() {
                if *s {
                    *s = false;
                    out(GhostNote {
                        offset: (len.saturating_sub(1)) as u32,
                        key: k as u8,
                        pitch: k as f32,
                        vel: 0.0,
                    });
                }
            }
            // A worn ghost may be remembered and come back once more.
            if self.play_gen < 3 {
                let slot = self.next_slot;
                self.phrases[slot] = *self.play;
                self.next_slot = (slot + 1) % PHRASES;
                self.maybe_schedule(end, sr, seed, slot, amount, wait);
            }
        }
    }
}

impl Default for Ghost {
    fn default() -> Self {
        Self::new()
    }
}

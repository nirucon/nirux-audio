//! The whole instrument on the audio thread: notes routed to the four
//! tracks (armed tracks or one MIDI channel per track, key ranges, the
//! scale), the tracks rendered in short slices, summed with their sends
//! into the master bus, snapshots morphing, a bounce recording, the meters.
//!
//! Nothing here allocates or locks: buffers are made in `new`, samples
//! and bounce buffers arrive through the loader's hand-off with `try_lock`.
use crate::bounce::Bounce;
use crate::loader::{Audio, Hand, TRASH};
use crate::master::Master;
use crate::params::*;
use crate::snap::Morph;
use crate::track::{Track, TrackCtx};
use niruaudio::plugin::{AuxBus, Note, NoteKind, Transport};
use niruaudio::shared::Shared;
use std::sync::Arc;

/// The longest slice the tracks render at once (samples).
pub const CHUNK: usize = 64;

/// Display slots the engine writes (and a few the editor writes).
pub mod scope {
    use super::TRACKS;
    /// Per track: peak left, peak right (linear, post fader), notes held,
    /// the source's activity 0..1 (sounding), and the gain reduction of
    /// nothing yet (spare).
    pub const TRACK: usize = 0;
    pub const T_STRIDE: usize = 6;
    pub const T_PEAK_L: usize = 0;
    pub const T_PEAK_R: usize = 1;
    pub const T_HELD: usize = 2;
    pub const T_ACTIVE: usize = 3;
    pub const MASTER_L: usize = TRACK + TRACKS * T_STRIDE;
    pub const MASTER_R: usize = MASTER_L + 1;
    /// Glue compressor and limiter gain reduction (dB, positive).
    pub const GLUE_GR: usize = MASTER_L + 2;
    pub const LIMIT_GR: usize = MASTER_L + 3;
    /// Song position in quarter notes, tempo, playing (0 or 1) and the
    /// bar length in quarter notes.
    pub const BEATS: usize = MASTER_L + 4;
    pub const BPM: usize = MASTER_L + 5;
    pub const PLAYING: usize = MASTER_L + 6;
    pub const BAR_BEATS: usize = MASTER_L + 7;
    /// The tape counter: seconds of play since the start.
    pub const TAPE_SECS: usize = MASTER_L + 8;
    /// Reel angle in turns (keeps growing while playing or sounding).
    pub const REEL: usize = MASTER_L + 9;
    /// The snapshot that sounds (0..7), morph progress 0..1 (1 done).
    pub const SNAP_NOW: usize = MASTER_L + 10;
    pub const MORPH: usize = MASTER_L + 11;
    /// `bounce::ST_*` and its progress 0..1.
    pub const BOUNCE_STATE: usize = MASTER_L + 12;
    pub const BOUNCE_PROGRESS: usize = MASTER_L + 13;
    /// Notes seen (a counter for activity lights).
    pub const NOTE_ACT: usize = MASTER_L + 14;
    /// Written by the editor: 1 asks for a bounce, 2 cancels one.
    pub const BOUNCE_REQ: usize = MASTER_L + 15;
    /// Written by the editor: panic (1).
    pub const PANIC_REQ: usize = MASTER_L + 16;
    /// Keys held from any input: eight slots of 16 keys as bits.
    pub const KEYS: usize = MASTER_L + 17;
    /// The reverb's freeze level 0..1.
    pub const FREEZE: usize = MASTER_L + 25;
    /// The loader's state per track: 0 none, 1 loading, 2 loaded, 3 error.
    pub const SAMPLE_STATE: usize = MASTER_L + 26;
    /// The engine's own sample rate.
    pub const SR: usize = MASTER_L + 30;
    pub const LEN: usize = MASTER_L + 32;
    /// Free for the editor (pages, the app): 16 slots after the engine's.
    pub const EDITOR: usize = LEN;
    pub const END: usize = LEN + 16;
}

/// What a track hears of the global settings for a slice.
pub struct Global {
    pub bpm: f64,
    pub beats: f64,
    pub playing: bool,
    pub bar_beats: f64,
    pub any_solo: bool,
    pub bend_semis: f32,
}

pub struct Four {
    sr: f32,
    pub shared: Arc<Shared>,
    pub tracks: [Box<Track>; TRACKS],
    pub master: Box<Master>,
    pub morph: Box<Morph>,
    pub bounce: Box<Bounce>,
    pub hand: Arc<Hand>,
    /// The values the sound uses: the host's, with a morph on top.
    eff: Vec<f32>,
    /// Per track output of the slice, and the two send buses.
    tl: [[f32; CHUNK]; TRACKS],
    tr: [[f32; CHUNK]; TRACKS],
    al: [f32; CHUNK],
    ar: [f32; CHUNK],
    bl: [f32; CHUNK],
    br: [f32; CHUNK],
    /// Our own clock when the host gives no song position (the app's
    /// tempo, or a stopped host).
    beats: f64,
    tape_secs: f64,
    reel: f64,
    /// The key each held key was snapped to by the scale (per input key),
    /// and which tracks took it (bits).
    snapped: [u8; 128],
    took: [u8; 128],
    keys: [u16; 8],
    note_act: u32,
    peaks: [[f32; 2]; TRACKS],
    mpeak: [f32; 2],
    meter_n: usize,
    /// Old audio waiting to go back to the loader.
    keep: [Option<Arc<Audio>>; TRASH],
}

impl Four {
    pub fn new(sr: f32, shared: Arc<Shared>, hand: Arc<Hand>) -> Self {
        let sr = sr.max(8000.0);
        Four {
            sr,
            tracks: std::array::from_fn(|t| Box::new(Track::new(sr, t))),
            master: Box::new(Master::new(sr)),
            morph: Box::new(Morph::new()),
            bounce: Box::new(Bounce::new()),
            hand,
            eff: defaults(),
            tl: [[0.0; CHUNK]; TRACKS],
            tr: [[0.0; CHUNK]; TRACKS],
            al: [0.0; CHUNK],
            ar: [0.0; CHUNK],
            bl: [0.0; CHUNK],
            br: [0.0; CHUNK],
            beats: 0.0,
            tape_secs: 0.0,
            reel: 0.0,
            snapped: [0; 128],
            took: [0; 128],
            keys: [0; 8],
            note_act: 0,
            peaks: [[0.0; 2]; TRACKS],
            mpeak: [0.0; 2],
            meter_n: 0,
            keep: Default::default(),
            shared,
        }
    }

    pub fn reset(&mut self) {
        for t in self.tracks.iter_mut() {
            t.reset();
        }
        self.master.reset();
        self.morph.reset();
        self.snapped = [0; 128];
        self.took = [0; 128];
        self.keys = [0; 8];
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    /// Nothing sounds and nothing will (the host may let us sleep).
    pub fn idle(&self) -> bool {
        self.tracks.iter().all(|t| t.idle()) && self.master.idle() && !self.bounce.busy()
    }

    /// The longest tail after the last note (seconds).
    pub fn tail_s(&self) -> f32 {
        let t = self
            .tracks
            .iter()
            .map(|t| t.tail_s(&self.eff))
            .fold(0.0f32, f32::max);
        t + Master::tail_s(&self.eff)
    }

    /// The values the sound used last (the host's with the morph).
    pub fn effective(&self) -> &[f32] {
        &self.eff
    }

    fn track_hears(&self, v: &[f32], t: usize, key: Option<u8>, channel: u8) -> bool {
        let mode = v[MIDI_MODE] as usize;
        let ok_route = if mode == 1 {
            let ch = v[tp(t, T_CHANNEL)] as usize;
            ch == 0 || ch == channel as usize + 1
        } else {
            v[tp(t, T_ARM)] >= 0.5 || (!self.any_armed(v) && t == 0)
        };
        if !ok_route {
            return false;
        }
        match key {
            Some(k) => {
                let lo = v[tp(t, T_KEY_LO)].round() as i32;
                let hi = v[tp(t, T_KEY_HI)].round() as i32;
                (lo..=hi).contains(&(k as i32))
            }
            None => true,
        }
    }

    fn any_armed(&self, v: &[f32]) -> bool {
        (0..TRACKS).any(|t| v[tp(t, T_ARM)] >= 0.5)
    }

    fn note(&mut self, n: &Note) {
        let v = &self.eff;
        match n.kind {
            NoteKind::On { key, velocity } => {
                let k = snap_to_scale(key, v[SCALE] as usize, v[ROOT] as usize);
                let mut mask = 0u8;
                for t in 0..TRACKS {
                    if self.track_hears(v, t, Some(key), n.channel) {
                        mask |= 1 << t;
                    }
                }
                // A key struck again before its note-off: end the old one.
                if self.took[key as usize] != 0 {
                    let (old, om) = (self.snapped[key as usize], self.took[key as usize]);
                    for t in 0..TRACKS {
                        if om & (1 << t) != 0 {
                            self.tracks[t].note_off(&self.eff, old);
                        }
                    }
                }
                self.snapped[key as usize] = k;
                self.took[key as usize] = mask;
                for t in 0..TRACKS {
                    if mask & (1 << t) != 0 {
                        self.tracks[t].note_on(&self.eff, k, velocity);
                    }
                }
                self.keys[(key / 16) as usize] |= 1 << (key % 16);
                self.note_act = self.note_act.wrapping_add(1);
            }
            NoteKind::Off { key, .. } | NoteKind::Choke { key } => {
                let (k, mask) = (self.snapped[key as usize], self.took[key as usize]);
                for t in 0..TRACKS {
                    if mask & (1 << t) != 0 {
                        self.tracks[t].note_off(&self.eff, k);
                    }
                }
                self.took[key as usize] = 0;
                self.keys[(key / 16) as usize] &= !(1 << (key % 16));
            }
            NoteKind::AllOff { sound } => {
                for t in self.tracks.iter_mut() {
                    if sound {
                        t.kill();
                    } else {
                        t.notes_off();
                    }
                }
                self.took = [0; 128];
                self.keys = [0; 8];
                if sound {
                    self.master.kill_tails();
                }
            }
            NoteKind::Program(p) => {
                // Program changes 0..7 recall the snapshots.
                if p < 8 {
                    self.shared.set_from_audio(SNAPSHOT, p as f32);
                    self.morph.request(p as usize);
                }
            }
            kind => {
                for t in 0..TRACKS {
                    if self.track_hears(v, t, None, n.channel) {
                        match kind {
                            NoteKind::Bend(b) => self.tracks[t].bend(b),
                            NoteKind::Cc(1, x) => self.tracks[t].wheel(x),
                            NoteKind::Cc(64, x) => self.tracks[t].sustain(&self.eff, x >= 0.5),
                            NoteKind::Pressure(x) => self.tracks[t].pressure(x),
                            NoteKind::PolyPressure { value, .. } => self.tracks[t].pressure(value),
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    /// Stop everything at once (the editor's panic).
    pub fn panic(&mut self) {
        for t in self.tracks.iter_mut() {
            t.kill();
        }
        self.master.kill_tails();
        self.took = [0; 128];
        self.keys = [0; 8];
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
        // Flush denormals here too: the app calls this without the kit's
        // host wrapper (the reverb and the pianos' tails would crawl).
        let _guard = niruaudio::dsp::DenormalGuard::new();
        let n = l.len().min(r.len());
        // The values the sound uses this block.
        self.eff.copy_from_slice(&values[..PARAM_COUNT]);
        self.morph
            .block(&self.shared, values, &mut self.eff, n as f32 / self.sr);
        // Samples and bounces from the loader thread; rendering faster
        // than real time, first wait (at most 30 s) until it has put in
        // what the text slots name, so a render right after opening a
        // project has its tape loops from the first block (1.6.3).
        if transport.offline && self.hand.served.load(std::sync::atomic::Ordering::Acquire) {
            let (h, sh) = (&self.hand, &self.shared);
            niruaudio::settle::wait(|| {
                h.settled
                    .is(sh.strings_gen.load(std::sync::atomic::Ordering::Acquire))
                    || h.stop.load(std::sync::atomic::Ordering::Acquire)
            });
        }
        {
            let tracks = &mut self.tracks;
            self.hand
                .poll(&mut self.keep, |t, new| tracks[t].swap_sample(new));
        }
        if sget(&self.shared, scope::PANIC_REQ) >= 0.5 {
            sset(&self.shared, scope::PANIC_REQ, 0.0);
            self.panic();
        }

        // Where we are in the song.
        let bpm = if transport.tempo > 1.0 {
            transport.tempo
        } else {
            self.eff[TEMPO] as f64
        };
        let bar_beats = transport.bar_beats();
        let host_pos = transport.beats.filter(|_| transport.playing);
        let playing = transport.playing;
        if let Some(b) = host_pos {
            self.beats = b;
        }
        let spb = 60.0 / bpm / self.sr as f64;
        let any_solo = (0..TRACKS).any(|t| self.eff[tp(t, T_SOLO)] >= 0.5);
        let bend_semis = BEND_SEMIS[(self.eff[BEND_RANGE] as usize).min(BEND_SEMIS.len() - 1)];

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
            let g = Global {
                bpm,
                beats: self.beats,
                playing,
                bar_beats,
                any_solo,
                bend_semis,
            };
            self.al[..len].fill(0.0);
            self.ar[..len].fill(0.0);
            self.bl[..len].fill(0.0);
            self.br[..len].fill(0.0);
            for t in 0..TRACKS {
                let ctx = TrackCtx { g: &g };
                let (tl, tr) = (&mut self.tl[t][..len], &mut self.tr[t][..len]);
                self.tracks[t].render(
                    &self.eff,
                    &ctx,
                    tl,
                    tr,
                    (&mut self.al[..len], &mut self.ar[..len]),
                    (&mut self.bl[..len], &mut self.br[..len]),
                );
            }
            // The bounce takes the tracks it was asked for, post fader.
            self.bounce.capture(
                &g,
                self.sr,
                len,
                |t| (&self.tl[t][..len], &self.tr[t][..len]),
                &self.shared,
                &self.hand,
            );
            let (ol, or) = (&mut l[pos..end], &mut r[pos..end]);
            ol.fill(0.0);
            or.fill(0.0);
            for t in 0..TRACKS {
                for i in 0..len {
                    ol[i] += self.tl[t][i];
                    or[i] += self.tr[t][i];
                }
                let (pl, pr) = peak2(&self.tl[t][..len], &self.tr[t][..len]);
                self.peaks[t][0] = self.peaks[t][0].max(pl);
                self.peaks[t][1] = self.peaks[t][1].max(pr);
                if let Some((al, ar)) = aux.get_mut(t) {
                    if al.len() >= end && ar.len() >= end {
                        al[pos..end].copy_from_slice(&self.tl[t][..len]);
                        ar[pos..end].copy_from_slice(&self.tr[t][..len]);
                    }
                }
            }
            self.master.process(
                &self.eff,
                bpm,
                ol,
                or,
                (&self.al[..len], &self.ar[..len]),
                (&self.bl[..len], &self.br[..len]),
            );
            let (pl, pr) = peak2(ol, or);
            self.mpeak[0] = self.mpeak[0].max(pl);
            self.mpeak[1] = self.mpeak[1].max(pr);
            if host_pos.is_none() {
                self.beats += len as f64 * spb * if playing { 1.0 } else { 0.0 };
            } else {
                self.beats += len as f64 * spb;
            }
            let moving = playing || !self.tracks.iter().all(|t| t.idle());
            if playing {
                self.tape_secs += len as f64 / self.sr as f64;
            }
            if moving {
                // About one turn every 1.9 s, like a cassette's take-up reel.
                self.reel = (self.reel + len as f64 / self.sr as f64 * 0.53) % 1_000.0;
            }
            pos = end;
        }
        while ev < notes.len() {
            let note = notes[ev];
            self.note(&note);
            ev += 1;
        }
        self.meters(n, bpm, bar_beats, playing);
    }

    fn meters(&mut self, n: usize, bpm: f64, bar_beats: f64, playing: bool) {
        self.meter_n += n;
        let s = &self.shared;
        // Peaks are held until the editor has had a chance to see them
        // (about 30 times a second).
        if self.meter_n < (self.sr / 30.0) as usize {
            return;
        }
        self.meter_n = 0;
        for t in 0..TRACKS {
            let b = scope::TRACK + t * scope::T_STRIDE;
            sset(s, b + scope::T_PEAK_L, self.peaks[t][0]);
            sset(s, b + scope::T_PEAK_R, self.peaks[t][1]);
            sset(s, b + scope::T_HELD, self.tracks[t].held() as f32);
            sset(
                s,
                b + scope::T_ACTIVE,
                if self.tracks[t].idle() { 0.0 } else { 1.0 },
            );
            self.peaks[t] = [0.0; 2];
        }
        sset(s, scope::MASTER_L, self.mpeak[0]);
        sset(s, scope::MASTER_R, self.mpeak[1]);
        self.mpeak = [0.0; 2];
        sset(s, scope::GLUE_GR, self.master.glue_gr());
        sset(s, scope::LIMIT_GR, self.master.limit_gr());
        sset(s, scope::BEATS, self.beats as f32);
        sset(s, scope::BPM, bpm as f32);
        sset(s, scope::PLAYING, if playing { 1.0 } else { 0.0 });
        sset(s, scope::BAR_BEATS, bar_beats as f32);
        sset(s, scope::TAPE_SECS, self.tape_secs as f32);
        sset(s, scope::REEL, self.reel as f32);
        sset(s, scope::SNAP_NOW, self.morph.current() as f32);
        sset(s, scope::MORPH, self.morph.progress());
        sset(s, scope::NOTE_ACT, (self.note_act % 1_000_000) as f32);
        for (i, k) in self.keys.iter().enumerate() {
            sset(s, scope::KEYS + i, *k as f32);
        }
        sset(s, scope::FREEZE, self.master.freeze_level());
        sset(s, scope::SR, self.sr);
        self.bounce.publish(s);
    }
}

/// A display slot's value (0 when out of range).
#[inline]
pub fn sget(s: &Shared, i: usize) -> f32 {
    s.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

/// Set a display slot (ignored when out of range).
#[inline]
pub fn sset(s: &Shared, i: usize, v: f32) {
    if let Some(a) = s.scope.get(i) {
        a.set(v);
    }
}

fn peak2(l: &[f32], r: &[f32]) -> (f32, f32) {
    let mut a = 0.0f32;
    let mut b = 0.0f32;
    for (x, y) in l.iter().zip(r) {
        a = a.max(x.abs());
        b = b.max(y.abs());
    }
    (a, b)
}

/// The key moved into the scale: down to the nearest scale step (ties
/// and steps between go down, which keeps a melody dark).
pub fn snap_to_scale(key: u8, scale: usize, root: usize) -> u8 {
    if scale == 0 || scale >= SCALE_STEPS.len() {
        return key;
    }
    let steps = SCALE_STEPS[scale];
    let rel = (key as i32 - root as i32).rem_euclid(12) as u8;
    let mut best = 0u8;
    for &s in steps {
        if s <= rel {
            best = s;
        }
    }
    let k = key as i32 - (rel - best) as i32;
    k.clamp(0, 127) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_moves_keys_down_into_it() {
        // A aeolian: A B C D E F G.
        assert_eq!(snap_to_scale(69, 1, 9), 69); // A
        assert_eq!(snap_to_scale(70, 1, 9), 69); // A# -> A
        assert_eq!(snap_to_scale(73, 1, 9), 72); // C# -> C
        assert_eq!(snap_to_scale(61, 0, 9), 61); // off
        assert_eq!(snap_to_scale(0, 1, 9), 0);
    }
}

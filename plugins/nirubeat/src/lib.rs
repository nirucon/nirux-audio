//! NIRUBEAT: a ritual drum machine for the NIRUX desktop. Twelve voices
//! synthesised from scratch (or played from user samples), a 32-step
//! sequencer with eight patterns locked to the host's position, kits as
//! presets, a master drive, glue, tape and a dark room, and seven extra
//! stereo outputs. CLAP and VST3 (an instrument that loads files).
pub mod display;
pub mod help;
pub mod kitgen;
pub mod kitmake;
pub mod kitmap;
pub mod library;
pub mod master;
pub mod midi;
pub mod packs;
pub mod params;
pub mod resample;
pub mod samples;
pub mod seq;
pub mod variants;
pub mod views;
pub mod voices;
pub mod wav;

use master::{Bus, Room};
use niruaudio::dsp::{db_to_gain, Biquad, DenormalGuard, Noise, Shape};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::EditorSpec;
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{AuxBus, Context, NoteKind, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use params::*;
use samples::{Boxes, Loader, Sample};
use seq::LaneClock;
use std::sync::Arc;
use voices::{decay_scale, Inst, Recipes, POLY};

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-ritual.toml"),
    include_str!("../presets/03-pagan-gathering.toml"),
    include_str!("../presets/04-foundry.toml"),
    include_str!("../presets/05-machine-liturgy.toml"),
    include_str!("../presets/06-blood-rite.toml"),
    include_str!("../presets/07-gothic-1983.toml"),
    include_str!("../presets/08-wasteland-march.toml"),
    include_str!("../presets/09-catacomb.toml"),
    include_str!("../presets/10-noir.toml"),
    include_str!("../presets/11-ashes.toml"),
    include_str!("../presets/12-funeral-doom.toml"),
    include_str!("../presets/13-bone-orchard.toml"),
    include_str!("../presets/14-monolith.toml"),
    include_str!("../presets/15-northern-fires.toml"),
    include_str!("../presets/16-stone-circle.toml"),
    include_str!("../presets/17-iron-forge-rite.toml"),
    include_str!("../presets/18-cold-cathedral-1984.toml"),
    include_str!("../presets/19-neon-funeral.toml"),
    include_str!("../presets/20-ambient-temple-1993.toml"),
    include_str!("../presets/21-smoke-room-noir.toml"),
    include_str!("../presets/22-tape-ghosts.toml"),
    include_str!("../presets/23-steel-cathedral.toml"),
    include_str!("../presets/24-black-factory.toml"),
    include_str!("../presets/25-gothic-machine-1986.toml"),
    include_str!("../presets/26-slaughter-hall.toml"),
    include_str!("../presets/27-black-basilica.toml"),
    include_str!("../presets/28-velvet-doom.toml"),
    include_str!("../presets/29-gated-cathedral-1985.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUBEAT",
    slug: "nirubeat",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "A drum machine with ritual, industrial and gothic kits, its own sequencer and separate outputs",
    clap_id: "io.github.nirucon.nirubeat",
    clap_features: &["instrument", "drum-machine", "stereo"],
    vst3_cid: [0x22, 0x29, 0x7b, 0x72, 0xec, 0xc6, 0x4f, 0x99, 0x9a, 0xdb, 0x3a, 0x82, 0x97, 0x97, 0x42, 0x67],
    vst3_category: "Instrument|Drum",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirubeat",
    lv2_class: "lv2:InstrumentPlugin",
};

/// Internal block length.
pub const CHUNK: usize = 256;
const MAX_EVENTS: usize = 512;

// Slots of `Shared::scope` (after the loader's per-voice sample states).
pub const SC_STEP: usize = samples::S_SAMPLE + VOICES;
pub const SC_FLASH: usize = SC_STEP + 1;
pub const SC_AUDITION: usize = SC_FLASH + VOICES;
pub const SC_DRAG_PARAM: usize = SC_AUDITION + 1;
pub const SC_DRAG_Y: usize = SC_DRAG_PARAM + 1;
pub const SC_DRAG_N: usize = SC_DRAG_Y + 1;
pub const SC_PAINT: usize = SC_DRAG_N + 1;
pub const SC_PAINT_LAST: usize = SC_PAINT + 1;
pub const SC_FINE: usize = SC_PAINT_LAST + 1;
pub const SC_PLAY_PATTERN: usize = SC_FINE + 1;
/// Each voice's level for the mixer's meters (linear peak, falling).
pub const SC_METER: usize = SC_PLAY_PATTERN + 1;
/// The main output's level.
pub const SC_METER_MAIN: usize = SC_METER + VOICES;
/// The song entry that plays (-1: song mode is not playing).
pub const SC_SONG_POS: usize = SC_METER_MAIN + 1;
/// The host tempo (for the MIDI export).
pub const SC_TEMPO: usize = SC_SONG_POS + 1;
/// The editor's view: 0 grid, 1 mixer, 2 song (editor state, not saved).
pub const SC_VIEW: usize = SC_TEMPO + 1;
/// Bumped by mixer and song mouse events so their displays redraw.
pub const SC_VIEW_TICK: usize = SC_VIEW + 1;
/// The PATTERNS view: the source shown (0 kits, 1 packs, 2 the user's).
pub const SC_LIB_SRC: usize = SC_VIEW_TICK + 1;
/// The PATTERNS view: the page of the list.
pub const SC_LIB_PAGE: usize = SC_LIB_SRC + 1;
/// A SAVE waiting for its name: 1 to 8 one pattern (A to H), 9 all.
pub const SC_LIB_SAVE: usize = SC_LIB_PAGE + 1;
pub const SCOPE_LEN: usize = SC_LIB_SAVE + 1;

/// The General MIDI drum notes, then the chromatic map from C1 (24).
pub fn note_voice(key: u8) -> Option<usize> {
    Some(match key {
        24..=35 => (key - 24) as usize,
        36 => KICK,
        37 => CLAP,
        38 | 40 => SNARE,
        39 => CLAP,
        41 | 43 | 45 => TOM_LO,
        47 | 48 | 50 => TOM_HI,
        42 | 44 => HAT_C,
        46 => HAT_O,
        49 | 52 | 55 | 57 => GONG,
        51 | 53 | 56 | 59 => METAL,
        54 | 69 | 70 | 82 => CHAIN,
        60..=64 => FRAME,
        65 | 66 => WAR,
        _ => return None,
    })
}

/// The note the editor and NOTES give each voice in the General MIDI map.
pub const GM_NOTE: [u8; VOICES] = [36, 65, 38, 39, 41, 48, 60, 42, 46, 56, 54, 49];

/// Every key that plays a voice, named for the host's MIDI editor (CLAP
/// note names and the REAPER note-name file): the chromatic map from 24,
/// then the General MIDI drum keys. The two maps share no key.
pub static NOTE_NAMES: [(u8, &str); 45] = [
    (24, "24 Kick"),
    (25, "25 War Drum"),
    (26, "26 Snare"),
    (27, "27 Clap"),
    (28, "28 Tom Low"),
    (29, "29 Tom High"),
    (30, "30 Frame Drum"),
    (31, "31 Hat Closed"),
    (32, "32 Hat Open"),
    (33, "33 Metal"),
    (34, "34 Chain"),
    (35, "35 Gong"),
    (36, "36 Kick"),
    (37, "37 Clap"),
    (38, "38 Snare"),
    (39, "39 Clap"),
    (40, "40 Snare"),
    (41, "41 Tom Low"),
    (42, "42 Hat Closed"),
    (43, "43 Tom Low"),
    (44, "44 Hat Closed"),
    (45, "45 Tom Low"),
    (46, "46 Hat Open"),
    (47, "47 Tom High"),
    (48, "48 Tom High"),
    (49, "49 Gong"),
    (50, "50 Tom High"),
    (51, "51 Metal"),
    (52, "52 Gong"),
    (53, "53 Metal"),
    (54, "54 Chain"),
    (55, "55 Gong"),
    (56, "56 Metal"),
    (57, "57 Gong"),
    (59, "59 Metal"),
    (60, "60 Frame Drum"),
    (61, "61 Frame Drum"),
    (62, "62 Frame Drum"),
    (63, "63 Frame Drum"),
    (64, "64 Frame Drum"),
    (65, "65 War Drum"),
    (66, "66 War Drum"),
    (69, "69 Chain"),
    (70, "70 Chain"),
    (82, "82 Chain"),
];

/// The note name of a key with middle C = C4 = 60 (REAPER's default).
pub fn key_name(key: u8) -> String {
    const N: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", N[key as usize % 12], key as i32 / 12 - 1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum EvKind {
    Hit { vel: f32, accent: bool },
    Choke,
}

#[derive(Clone, Copy, Debug)]
struct Ev {
    off: u32,
    voice: u8,
    kind: EvKind,
}

/// Each voice's own processing after its hits.
struct Strip {
    tone: Biquad,
    tone_v: f32,
    tone_on: bool,
    level: f32,
    pl: f32,
    pr: f32,
    /// Samples of filter tail left after the last hit ended.
    tail: u32,
}

/// A voice's level and pan gains from its knobs. A voice is silent when
/// muted, or when another voice is soloed and it is not.
pub fn strip_targets(values: &[f32], v: usize) -> (f32, f32, f32) {
    let p = |f| values[voice_param(v, f)];
    let any_solo = (0..VOICES).any(|u| values[solo_param(u)] >= 0.5);
    let soloed_out = any_solo && values[solo_param(v)] < 0.5;
    let level = if soloed_out || p(F_MUTE) >= 0.5 || p(F_LEVEL) <= -47.9 {
        0.0
    } else {
        db_to_gain(p(F_LEVEL))
    };
    let th = (p(F_PAN) + 100.0) / 200.0 * std::f32::consts::FRAC_PI_2;
    let k = std::f32::consts::SQRT_2;
    (level, th.cos() * k, th.sin() * k)
}

/// The natural decay (s) of each voice at noon (its longest type), for
/// the reported tail.
const NATURAL: [f32; VOICES] = [1.4, 3.5, 2.0, 0.6, 1.3, 1.3, 0.9, 0.12, 1.2, 2.4, 1.8, 12.0];

pub struct NiruBeat {
    sr: f32,
    shared: Arc<Shared>,
    insts: Vec<Inst>,
    strips: Vec<Strip>,
    vbuf: Vec<f32>,
    room_l: Vec<f32>,
    room_r: Vec<f32>,
    room: Room,
    bus: Bus,
    clock: seq::Clock,
    hits: Box<[seq::Hit; 256]>,
    events: Vec<Ev>,
    samples: Vec<Option<Box<Sample>>>,
    boxes: Boxes,
    _loader: Loader,
    seeds: Noise,
    flash: [f32; VOICES],
    /// Each voice's peak in the current block, and the falling meters.
    peaks: [f32; VOICES],
    meters: [f32; VOICES + 1],
    tail_s: f32,
    /// Hits since creation (for tests).
    pub hit_count: u64,
    /// Samples processed since creation.
    pub played: u64,
    /// The latest hits as (absolute sample, voice), for tests; fixed
    /// capacity, never grows on the audio thread.
    pub trace: Vec<(u64, u8)>,
    /// Where the current chunk starts (absolute sample).
    chunk_at: u64,
    /// The sample in the chunk where the current hit lands.
    cursor: usize,
    /// Smoothed values start at their targets.
    primed: bool,
}

impl NiruBeat {
    /// Whether a user sample is playing on voice `v` (for tests).
    pub fn has_sample(&self, v: usize) -> bool {
        self.samples[v].is_some()
    }

    pub fn samples_pending(&self) -> bool {
        self.boxes.iter().any(|b| b.pending())
    }

    /// Rendering faster than real time (a bounce or a freeze): there is no
    /// deadline, so wait until the loader has read every sample the
    /// project names instead of playing the synthesised voices at the
    /// start of the render. Bounded (30 s), so a stuck disk cannot hang
    /// the host.
    fn wait_offline(&self) {
        use std::time::{Duration, Instant};
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(30)
            && !self._loader.quit.load(std::sync::atomic::Ordering::Acquire)
            && self._loader.done.load(std::sync::atomic::Ordering::Acquire)
                != self
                    .shared
                    .strings_gen
                    .load(std::sync::atomic::Ordering::Acquire)
        {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn trigger(&mut self, values: &[f32], v: usize, vel: f32, accent: bool) {
        let p = |f| values[voice_param(v, f)];
        let sens = values[VELOCITY] * 0.01;
        let acc = values[ACCENT] * 0.01;
        let mut gain = (1.0 - sens) + sens * vel.clamp(0.0, 1.0).powf(1.6);
        let mut hard = vel * 0.6;
        if accent {
            gain *= db_to_gain(8.0 * acc);
            hard += 0.2 + 0.4 * acc;
        }
        let sample = self.samples[v].is_some();
        let ratio = 1.0;
        let hit = voices::Hit {
            voice: v,
            kind: p(F_TYPE) as usize,
            tune: p(F_TUNE),
            decay: p(F_DECAY),
            snap: p(F_SNAP) * 0.01,
            gain,
            hard,
            seed: self.seeds.next().to_bits(),
            sample,
        };
        let base = v * POLY;
        // Drums with one skin cut their last hit short; ringing metal,
        // gongs and big drums let it ring.
        let mono = !matches!(v, WAR | METAL | CHAIN | GONG);
        if mono {
            for inst in &mut self.insts[base..base + POLY] {
                inst.choke(if v == KICK { 12.0 } else { 30.0 });
            }
        }
        let slot = (base..base + POLY)
            .find(|&i| !self.insts[i].active)
            .unwrap_or_else(|| {
                (base..base + POLY)
                    .min_by(|&a, &b| {
                        self.insts[a]
                            .loudness()
                            .total_cmp(&self.insts[b].loudness())
                    })
                    .unwrap_or(base)
            });
        self.insts[slot].trigger(&hit, ratio);
        self.strips[v].tail = (0.25 * self.sr) as u32;
        self.flash[v] = 1.0;
        self.hit_count += 1;
        if self.trace.len() < self.trace.capacity() {
            self.trace
                .push((self.chunk_at + self.cursor as u64, v as u8));
        }
    }

    fn push(&mut self, ev: Ev) {
        if self.events.len() < MAX_EVENTS {
            self.events.push(ev);
        }
    }

    /// One chunk (at most CHUNK samples) at `start` of the plugin's slice.
    fn chunk(
        &mut self,
        values: &[f32],
        ctx: &Context,
        start: usize,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        let n = l.len();
        self.events.clear();
        // Notes.
        for nt in ctx.notes {
            let at = nt.offset as usize;
            if at < start || at >= start + n {
                continue;
            }
            let off = (at - start) as u32;
            match nt.kind {
                NoteKind::On { key, velocity } => {
                    if let Some(v) = note_voice(key) {
                        self.push(Ev {
                            off,
                            voice: v as u8,
                            kind: EvKind::Hit {
                                vel: velocity,
                                accent: false,
                            },
                        });
                    }
                }
                NoteKind::Choke { key } => {
                    if let Some(v) = note_voice(key) {
                        self.push(Ev {
                            off,
                            voice: v as u8,
                            kind: EvKind::Choke,
                        });
                    }
                }
                NoteKind::AllOff { .. } => {
                    for v in 0..VOICES {
                        self.push(Ev {
                            off,
                            voice: v as u8,
                            kind: EvKind::Choke,
                        });
                    }
                }
                _ => {}
            }
        }
        // An audition from the editor.
        let aud = self.shared.scope[SC_AUDITION].get();
        if aud >= 1.0 && start == 0 {
            self.shared.scope[SC_AUDITION].set(0.0);
            let v = (aud as usize - 1).min(VOICES - 1);
            self.push(Ev {
                off: 0,
                voice: v as u8,
                kind: EvKind::Hit {
                    vel: 0.9,
                    accent: false,
                },
            });
        }
        // The sequencer.
        let mode = values[PLAY] as usize;
        let t = ctx.transport;
        let bpm = t.bpm();
        let dp = bpm / 60.0 / self.sr as f64;
        let pos = match mode {
            0 if t.playing => match t.beats {
                Some(b) => Some(b + (ctx.block_offset + start) as f64 * dp),
                None => {
                    let p = self.clock.free_pos;
                    self.clock.free_pos += n as f64 * dp;
                    Some(p)
                }
            },
            1 => {
                let p = self.clock.free_pos;
                self.clock.free_pos += n as f64 * dp;
                Some(p)
            }
            _ => None,
        };
        let pat = values[PATTERN] as usize % seq::PATTERN_COUNT;
        self.shared.scope[SC_TEMPO].set(bpm as f32);
        let song = values[SONG] >= 0.5 && seq::song_len(&self.shared) > 0;
        match pos {
            Some(p0) if song => {
                self.song_hits(p0, n, dp, values, bpm);
            }
            Some(p0) => {
                let (len, res) = seq::header(&self.shared, pat);
                let mut lanes = [seq::Lane::default(); VOICES];
                for (v, lane) in lanes.iter_mut().enumerate() {
                    *lane = seq::Lane::read(&self.shared, pat, v);
                }
                let g = seq::Groove {
                    pattern: pat,
                    len,
                    res,
                    swing: values[SWING] as f64 * 0.01,
                    humanize: values[HUMANIZE] as f64 * 0.01,
                    bpm,
                    steps: None,
                    salt: 0,
                };
                let mut count = 0;
                self.clock
                    .hits(p0, n, dp, &g, &lanes, &mut self.hits[..], &mut count);
                for k in 0..count {
                    let h = self.hits[k];
                    self.push(Ev {
                        off: h.offset as u32,
                        voice: h.voice as u8,
                        kind: EvKind::Hit {
                            vel: h.velocity,
                            accent: h.accent,
                        },
                    });
                }
                let q = seq::RES_BEATS[res];
                let step = ((p0 / q).floor() as i64).rem_euclid(len as i64);
                self.shared.scope[SC_STEP].set(step as f32);
                self.shared.scope[SC_PLAY_PATTERN].set(pat as f32);
                self.shared.scope[SC_SONG_POS].set(-1.0);
            }
            None => {
                self.clock.stop();
                self.shared.scope[SC_STEP].set(-1.0);
                self.shared.scope[SC_SONG_POS].set(-1.0);
            }
        }
        // Closed hats choke the open hat.
        let count = self.events.len();
        for k in 0..count {
            let e = self.events[k];
            if e.voice as usize == HAT_C && matches!(e.kind, EvKind::Hit { .. }) {
                self.push(Ev {
                    off: e.off,
                    voice: HAT_O as u8,
                    kind: EvKind::Choke,
                });
            }
        }
        // In time order; at the same sample a choke comes before a hit,
        // so a closed and an open hat written on one step both sound.
        let key = |e: &Ev| (e.off, !matches!(e.kind, EvKind::Choke));
        let evs = &mut self.events;
        for i in 1..evs.len() {
            let mut j = i;
            while j > 0 && key(&evs[j - 1]) > key(&evs[j]) {
                evs.swap(j - 1, j);
                j -= 1;
            }
        }
        // Voices.
        let (rl, rr) = (&mut self.room_l[..n], &mut self.room_r[..n]);
        rl.fill(0.0);
        rr.fill(0.0);
        for v in 0..VOICES {
            self.voice(values, v, l, r, aux);
        }
        // The room, then the bus.
        let decay = values[ROOM_DECAY] * 0.001;
        self.room.set(decay, values[ROOM_DARK] * 0.01);
        let wet = (values[ROOM] * 0.01).powf(1.5) * 1.6;
        self.room
            .process(&self.room_l[..n], &self.room_r[..n], l, r, wet);
        self.bus.process(
            values[DRIVE] * 0.01,
            values[GLUE] * 0.01,
            values[TAPE] * 0.01,
            values[OUTPUT],
            l,
            r,
        );
    }

    fn voice(
        &mut self,
        values: &[f32],
        v: usize,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        let n = l.len();
        let p = |f| values[voice_param(v, f)];
        let base = v * POLY;
        let has_events = self.events.iter().any(|e| e.voice as usize == v);
        let live = (base..base + POLY).any(|i| self.insts[i].active);
        // Level, pan and tone targets.
        let (level, tl, tr) = strip_targets(values, v);
        if !has_events && !live && self.strips[v].tail == 0 {
            let s = &mut self.strips[v];
            s.level = level;
            s.pl = tl;
            s.pr = tr;
            return;
        }
        let tone = p(F_TONE);
        {
            let s = &mut self.strips[v];
            if tone != s.tone_v {
                s.tone_v = tone;
                if tone < 49.5 {
                    let f = 250.0 * 2f32.powf(tone / 50.0 * 6.3);
                    s.tone.design(Shape::LowPass, self.sr, f, 0.707, 0.0);
                    // Near noon the low-pass melts into a wire, so the
                    // change to the shelf above noon is seamless.
                    s.tone.toward_wire((tone - 45.0) / 4.5);
                    s.tone_on = true;
                } else if tone > 50.5 || s.tone_on {
                    // Once the filter runs it keeps running (a flat shelf at
                    // noon): switching it out, or in from a cleared state,
                    // clicked while Tone was swept across the middle.
                    let db = if tone > 50.5 {
                        (tone - 50.0) * 0.24
                    } else {
                        0.0
                    };
                    s.tone.design(Shape::HighShelf, self.sr, 3200.0, 0.707, db);
                    s.tone_on = true;
                }
            }
        }
        let mut vbuf = std::mem::take(&mut self.vbuf);
        let buf = &mut vbuf[..n];
        buf.fill(0.0);
        let mut cursor = 0usize;
        let mut k = 0;
        while k <= self.events.len() {
            let (end, ev) = match self.events.get(k) {
                Some(e) if e.voice as usize == v => (e.off as usize, Some(*e)),
                Some(_) => {
                    k += 1;
                    continue;
                }
                None => (n, None),
            };
            let end = end.min(n);
            if end > cursor {
                let sample: &[f32] = self.samples[v].as_ref().map(|s| &s.data[..]).unwrap_or(&[]);
                for inst in &mut self.insts[base..base + POLY] {
                    inst.render(&mut buf[cursor..end], sample);
                }
                cursor = end;
            }
            match ev {
                Some(e) => {
                    self.cursor = cursor;
                    match e.kind {
                        EvKind::Hit { vel, accent } => {
                            self.trigger(values, v, vel, accent);
                        }
                        EvKind::Choke => {
                            for inst in &mut self.insts[base..base + POLY] {
                                inst.choke(if v == HAT_O { 12.0 } else { 6.0 });
                            }
                        }
                    }
                    k += 1;
                }
                None => break,
            }
        }
        let live = (base..base + POLY).any(|i| self.insts[i].active);
        let s = &mut self.strips[v];
        if live {
            s.tail = (0.25 * self.sr) as u32;
        } else {
            s.tail = s.tail.saturating_sub(n as u32);
        }
        // Drive, tone, level, pan.
        let drive = p(F_DRIVE) * 0.01;
        let dg = 1.0 + drive * 12.0;
        let dc = 1.0 / dg.powf(0.6);
        let ks = 1.0 - (-1.0 / (0.004 * self.sr)).exp();
        let send = p(F_ROOM) * 0.01;
        let out = p(F_OUT) as usize;
        let (ol, or): (&mut [f32], &mut [f32]) = if out == 0 {
            (l, r)
        } else if let Some(b) = aux.get_mut(out - 1) {
            (&mut *b.0, &mut *b.1)
        } else {
            self.vbuf = vbuf;
            return;
        };
        let room = out == 0 && send > 0.0;
        let mut pk = 0.0f32;
        for i in 0..n {
            let mut x = buf[i];
            if drive > 0.0 {
                x = voices::soft(x * dg) * dc;
            }
            if s.tone_on {
                x = s.tone.tick(x);
            }
            s.level += ks * (level - s.level);
            s.pl += ks * (tl - s.pl);
            s.pr += ks * (tr - s.pr);
            let a = x * s.level * s.pl;
            let b = x * s.level * s.pr;
            ol[i] += a;
            or[i] += b;
            pk = pk.max(a.abs()).max(b.abs());
            if room {
                self.room_l[i] += a * send;
                self.room_r[i] += b * send;
            }
        }
        self.peaks[v] = self.peaks[v].max(pk);
        self.vbuf = vbuf;
    }

    /// Song mode: the chain's entries each play one pass of their pattern,
    /// one after another from the song's start, and the chain loops. The
    /// entries that can sound in this chunk (the one before for its late
    /// hits) play with positions relative to their own start.
    fn song_hits(&mut self, p0: f64, n: usize, dp: f64, values: &[f32], bpm: f64) {
        let shared = self.shared.clone();
        let len = seq::song_len(&shared);
        let mut start = [0.0f64; seq::SONG_MAX + 1];
        let mut pats = [0usize; seq::SONG_MAX];
        for i in 0..len {
            pats[i] = seq::song_entry(&shared, i);
            start[i + 1] = start[i] + seq::pattern_beats(&shared, pats[i]);
        }
        let total = start[len];
        if !self.clock.advance(p0, n, dp) || total <= 0.0 {
            return;
        }
        let p1 = p0 + n as f64 * dp;
        let cycle = (p0 / total).floor();
        let rel = p0 - cycle * total;
        let e = (0..len).rfind(|&i| start[i] <= rel).unwrap_or(0);
        let entry_at = |gi: i64| -> (usize, f64) {
            let j = gi.rem_euclid(len as i64) as usize;
            let c = gi.div_euclid(len as i64) as f64;
            (j, c * total + start[j])
        };
        let g0 = cycle as i64 * len as i64 + e as i64;
        // Late hits: a step plus swing, ratchets and humanize.
        let late = 0.5 + 12.0 * bpm / 60_000.0 + 1e-9;
        let mut gi = g0;
        while gi > g0 - 8 {
            let (j, a) = entry_at(gi - 1);
            if a + (start[j + 1] - start[j]) + late <= p0 {
                break;
            }
            gi -= 1;
        }
        let mut count = 0;
        for _ in 0..64 {
            let (j, a) = entry_at(gi);
            if a >= p1 {
                break;
            }
            let pat = pats[j];
            let (plen, res) = seq::header(&shared, pat);
            let mut lanes = [seq::Lane::default(); VOICES];
            for (v, lane) in lanes.iter_mut().enumerate() {
                *lane = seq::Lane::read(&shared, pat, v);
            }
            let g = seq::Groove {
                pattern: pat,
                len: plen,
                res,
                swing: values[SWING] as f64 * 0.01,
                humanize: values[HUMANIZE] as f64 * 0.01,
                bpm,
                steps: Some((0, plen as i64)),
                salt: (gi as u64).wrapping_mul(64),
            };
            self.clock
                .lane_hits_in(p0 - a, n, dp, &g, &lanes, &mut self.hits[..], &mut count);
            gi += 1;
        }
        for k in 0..count {
            let h = self.hits[k];
            self.push(Ev {
                off: h.offset as u32,
                voice: h.voice as u8,
                kind: EvKind::Hit {
                    vel: h.velocity,
                    accent: h.accent,
                },
            });
        }
        let pat = pats[e];
        let (plen, res) = seq::header(&shared, pat);
        let q = seq::RES_BEATS[res];
        let step = (((rel - start[e]) / q).floor() as i64).clamp(0, plen as i64 - 1);
        shared.scope[SC_STEP].set(step as f32);
        shared.scope[SC_PLAY_PATTERN].set(pat as f32);
        shared.scope[SC_SONG_POS].set(e as f32);
    }
}

impl Plugin for NiruBeat {
    fn info() -> &'static PluginInfo {
        static I: PluginInfo = INFO;
        &I
    }
    fn params() -> &'static [ParamInfo] {
        &PARAMS
    }
    fn factory_presets() -> &'static [&'static str] {
        FACTORY
    }
    fn presets_load_data() -> bool {
        // A kit is sounds only: its patterns load from the PATTERNS view.
        false
    }
    fn editor() -> EditorSpec {
        display::editor_spec()
    }
    fn kind() -> PluginKind {
        PluginKind::Instrument
    }
    fn aux_outputs() -> &'static [&'static str] {
        AUX
    }
    fn note_names() -> &'static [(u8, &'static str)] {
        &NOTE_NAMES
    }
    fn data_len() -> usize {
        seq::DATA_LEN
    }
    fn strings() -> &'static [&'static str] {
        samples::STRINGS
    }
    fn preset_strings() -> &'static [usize] {
        // A kit carries the sample of each voice (since 0.10).
        &samples::PRESET_STRINGS
    }
    fn lcd_note(shared: &Shared) -> String {
        kitmake::lcd_note(shared)
    }
    fn scope_len() -> usize {
        SCOPE_LEN
    }
    fn lv2() -> bool {
        false
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sr.max(8000.0);
        // A new instance starts with an empty grid (since 0.7): it plays
        // MIDI from the host and nothing of its own until patterns are
        // drawn or loaded from the PATTERNS view.
        let boxes = samples::boxes();
        let loader = samples::spawn(shared.clone(), sr, boxes.clone());
        NiruBeat {
            sr,
            insts: (0..VOICES * POLY)
                .map(|i| Inst::new(sr, 0x1234_5677 + 977 * i as u32))
                .collect(),
            strips: (0..VOICES)
                .map(|_| Strip {
                    tone: Biquad::default(),
                    tone_v: 50.0,
                    tone_on: false,
                    level: 1.0,
                    pl: 1.0,
                    pr: 1.0,
                    tail: 0,
                })
                .collect(),
            vbuf: vec![0.0; CHUNK],
            room_l: vec![0.0; CHUNK],
            room_r: vec![0.0; CHUNK],
            room: Room::new(sr),
            bus: Bus::new(sr),
            clock: seq::Clock::new(),
            hits: Box::new([seq::Hit::default(); 256]),
            events: Vec::with_capacity(MAX_EVENTS),
            samples: (0..VOICES).map(|_| None).collect(),
            boxes,
            _loader: loader,
            seeds: Noise::new(0x5eed),
            flash: [0.0; VOICES],
            peaks: [0.0; VOICES],
            meters: [0.0; VOICES + 1],
            tail_s: 4.0,
            hit_count: 0,
            played: 0,
            trace: Vec::with_capacity(4096),
            chunk_at: 0,
            cursor: 0,
            primed: false,
            shared,
        }
    }
    fn reset(&mut self) {
        for i in self.insts.iter_mut() {
            i.active = false;
        }
        for s in self.strips.iter_mut() {
            s.tone.reset();
            s.tail = 0;
        }
        self.room.reset();
        self.bus.reset();
        self.clock = seq::Clock::new();
        self.primed = false;
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.process_aux(values, ctx, l, r, &mut []);
    }
    fn process_aux(
        &mut self,
        values: &[f32],
        ctx: &Context,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        let _guard = DenormalGuard::new();
        if !self.primed {
            self.primed = true;
            for (v, s) in self.strips.iter_mut().enumerate() {
                let (level, pl, pr) = strip_targets(values, v);
                s.level = level;
                s.pl = pl;
                s.pr = pr;
            }
            self.bus.prime(values[OUTPUT]);
        }
        if ctx.transport.offline {
            self.wait_offline();
        }
        // New samples: wait until the voice's sample hits have ended.
        for v in 0..VOICES {
            if self.boxes[v].pending() {
                let base = v * POLY;
                let busy =
                    self.samples[v].is_some() && (base..base + POLY).any(|i| self.insts[i].active);
                if busy {
                    for inst in &mut self.insts[base..base + POLY] {
                        inst.choke(5.0);
                    }
                } else if ctx.transport.offline {
                    self.boxes[v].take_wait(&mut self.samples[v]);
                } else {
                    self.boxes[v].take(&mut self.samples[v]);
                }
            }
        }
        let n = l.len();
        let mut at = 0;
        while at < n {
            let e = (at + CHUNK).min(n);
            let mut subs: [AuxBus; 8] = Default::default();
            let count = aux.len().min(8);
            for (k, b) in aux.iter_mut().take(count).enumerate() {
                subs[k] = (&mut b.0[at..e], &mut b.1[at..e]);
            }
            self.chunk_at = self.played + at as u64;
            self.chunk(
                values,
                ctx,
                at,
                &mut l[at..e],
                &mut r[at..e],
                &mut subs[..count],
            );
            at = e;
        }
        self.played += n as u64;
        // Meters for the mixer: peaks that fall 20 dB a second.
        let fall = db_to_gain(-20.0 * n as f32 / self.sr);
        let main = l.iter().chain(r.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
        for v in 0..=VOICES {
            let pk = if v < VOICES {
                std::mem::take(&mut self.peaks[v])
            } else {
                main
            };
            self.meters[v] = pk.max(self.meters[v] * fall);
            self.shared.scope[SC_METER + v].set(self.meters[v]);
        }
        // Lamps for the editor.
        let k = (-(n as f32) / (0.12 * self.sr)).exp();
        for v in 0..VOICES {
            self.shared.scope[SC_FLASH + v].set(self.flash[v]);
            self.flash[v] *= k;
        }
        // The reported tail follows the knobs.
        let mut t = 0.0f32;
        for (v, nat) in NATURAL.iter().enumerate() {
            t = t.max(nat * decay_scale(values[voice_param(v, F_DECAY)]));
        }
        self.tail_s = t + values[ROOM_DECAY] * 0.001;
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::background(id, c, rect, pal);
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }
    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        display::mouse(id, ev, x, y, rect, shared)
    }
    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        help::help(id, x, y, rect, shared)
    }
    fn reduction_db(&self) -> f32 {
        self.bus.reduction
    }
    fn tail_samples(&self) -> u32 {
        (self.tail_s * self.sr) as u32
    }
    fn self_noise(values: &[f32]) -> bool {
        // The sequencer must keep running (Host and Free).
        values[PLAY] < 1.5
    }
}

niruaudio::export_plugin!(NiruBeat);

#[cfg(test)]
mod kits;
#[cfg(test)]
mod tests;

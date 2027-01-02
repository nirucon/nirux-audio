//! The compiled project the audio thread plays: everything in samples,
//! every buffer allocated. Built on the control thread from a `Project`,
//! handed to the audio thread whole, dropped on the control thread.
use super::media::Media;
use crate::model::*;
use crate::tempo::TempoMap;
use std::collections::HashMap;
use std::sync::Arc;

/// The largest block the engine processes at once (bigger device blocks
/// are split).
pub const BLOCK: usize = 1024;
/// Parameter automation is applied every this many samples.
pub const AUTO_STEP: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PTarget {
    Volume,
    Pan,
    Send(usize),
    /// Engine slot index, parameter index.
    Param(usize, usize),
}

pub struct PLane {
    pub target: PTarget,
    /// (sample, value) in time order.
    pub points: Vec<(i64, f32)>,
    /// The values are decibels, joined in dB and read as a gain.
    pub db: bool,
}

impl PLane {
    /// The value at `s` (allocation-free).
    #[inline]
    pub fn at(&self, s: i64) -> f32 {
        let v = self.raw(s);
        if self.db {
            db_to_gain(v)
        } else {
            v
        }
    }

    #[inline]
    fn raw(&self, s: i64) -> f32 {
        let p = &self.points;
        if p.is_empty() {
            return 0.0;
        }
        if s <= p[0].0 {
            return p[0].1;
        }
        let i = p.partition_point(|q| q.0 <= s);
        if i >= p.len() {
            return p[p.len() - 1].1;
        }
        let (a, b) = (p[i - 1], p[i]);
        let span = (b.0 - a.0) as f32;
        if span <= 0.0 {
            return b.1;
        }
        a.1 + (b.1 - a.1) * ((s - a.0) as f32 / span)
    }
}

#[derive(Clone)]
pub struct PClip {
    pub start: i64,
    pub frames: u64,
    pub src: u64,
    pub media: Arc<Media>,
    pub gain: f32,
    pub fade_in: u64,
    pub fade_out: u64,
    /// The fades' shape (`model::fade_gain`).
    pub curve: u8,
    /// The model clip it plays (comp sections share it).
    pub clip: u32,
    /// The clip's gain envelope (model clip frames, dB) and where this
    /// engine clip starts in those frames (a comp section's offset).
    pub env: Vec<(u64, f32)>,
    pub eoff: u64,
    /// `model::STEREO_MODES` and the polarity.
    pub stereo: u8,
    pub flip: bool,
    /// The automatic crossfade in (frames from the start) and out (from
    /// `xout_at` for `xout` frames, silent after), with its curve.
    pub xin: u64,
    pub xout_at: u64,
    pub xout: u64,
    pub xcurve: u8,
    /// The crossfade in's own shape (1.4.1 comps: each boundary has its
    /// own; the automatic crossfades keep `xcurve` for both).
    pub xin_curve: u8,
}

impl PClip {
    pub fn end(&self) -> i64 {
        self.start + self.frames as i64
    }

    /// The clip's gain envelope at frame `f` of the clip.
    #[inline]
    pub fn env(&self, f: u64) -> f32 {
        let mut g = self.gain;
        if self.fade_in > 0 && f < self.fade_in {
            g *= crate::model::fade_gain(self.curve, f as f32 / self.fade_in as f32);
        }
        let left = self.frames.saturating_sub(f);
        if self.fade_out > 0 && left < self.fade_out {
            g *= crate::model::fade_gain(self.curve, left as f32 / self.fade_out as f32);
        }
        if !self.env.is_empty() {
            g *= db_to_gain(crate::model::env_at(&self.env, f + self.eoff));
        }
        if self.xin > 0 && f < self.xin {
            g *= crate::model::fade_gain(self.xin_curve, f as f32 / self.xin as f32);
        }
        if self.xout > 0 && f >= self.xout_at {
            let t = (f - self.xout_at) as f32 / self.xout as f32;
            g *= if t >= 1.0 {
                0.0
            } else {
                crate::model::fade_gain(self.xcurve, 1.0 - t)
            };
        }
        g
    }

    /// The left and right samples at source frame `src` as the clip's
    /// channel options play them (allocation-free).
    #[inline]
    pub fn frame(&self, src: u64) -> (f32, f32) {
        let a = self.media.sample(src, 0);
        let b = if self.media.channels > 1 {
            self.media.sample(src, 1)
        } else {
            a
        };
        let (l, r) = match self.stereo {
            1 => {
                let m = 0.5 * (a + b);
                (m, m)
            }
            2 => (a, a),
            3 => (b, b),
            4 => (b, a),
            _ => (a, b),
        };
        if self.flip {
            (-l, -r)
        } else {
            (l, r)
        }
    }
}

pub struct PTrack {
    pub id: u32,
    /// The engine's track state index (`TrackRt`).
    pub rt: usize,
    /// Index into the meters (the track's place in the project).
    pub meter: usize,
    pub kind: TrackKind,
    /// A bus: its bus buffer.
    pub bus: Option<usize>,
    pub instrument: Option<usize>,
    /// Note generators (NIRUOMEN) before the instrument.
    pub gens: Vec<usize>,
    pub fx: Vec<usize>,
    /// MIDI from the clips: (sample, message) in time order.
    pub midi: Vec<(i64, [u8; 3])>,
    /// Notes with a chance below 100 % (1.4): (sample, message, gate) in
    /// time order, gate = chance << 24 | seed (24 bits). The note on and
    /// its off share the gate, so both are decided alike on each pass.
    pub gated: Vec<(i64, [u8; 3], u32)>,
    pub audio: Vec<PClip>,
    /// Device input channels (left, right; right = left for mono).
    pub input: Option<(usize, usize)>,
    pub armed: bool,
    pub monitor: bool,
    /// 1.16 drums2: the track whose live MIDI this one plays (its own id,
    /// or the MIDI track of a KIT TO TRACKS piece track), and whether
    /// that track takes live MIDI by its arm button.
    pub live_from: u32,
    pub live_armed: bool,
    /// 1.16 drums2: KIT OUTPUTS, (the instrument's slot, its output) this
    /// audio track plays; it waits for that track (`wait`).
    pub aux_src: Option<(usize, usize)>,
    /// Monitoring on AUTO (tape-style punch monitoring applies).
    pub auto_mon: bool,
    pub trim: f32,
    pub vol: f32,
    pub pan: f32,
    /// A mono source (pan law instead of balance).
    pub mono: bool,
    pub audible: bool,
    pub phase: bool,
    /// (bus buffer, gain, pre fader).
    pub sends: Vec<(usize, f32, bool)>,
    // 1.6.1 outs
    /// The gains (left, right: level, pan and the cue's own level) into
    /// each cue mix, from the signal before the fader; 0 when not in it.
    pub cue: [(f32, f32); crate::cues::MAX_CUES],
    /// In some cue mix that plays.
    pub cue_any: bool,
    /// Plays into this bus buffer (None: the master).
    pub out: Option<usize>,
    pub lanes: Vec<PLane>,
    /// Delay to line up with the slowest track (plugin latency).
    pub delay: usize,
    /// Part morphing: the targets (`PMorph::targets`) of this track's
    /// fader, pan, sends and plugin parameters ((slot, parameter, target)).
    pub morph_vol: Option<usize>,
    pub morph_pan: Option<usize>,
    pub morph_sends: Vec<Option<usize>>,
    pub morph_params: Vec<(usize, usize, usize)>,
    /// A bus: how many tracks (in order) must be mixed before it may run
    /// (one past the last earlier track that plays or sends into it), so
    /// a worker thread reads the same bus input the single thread does.
    /// A track a follower moves also waits for the followed track.
    pub wait: usize,
    // 1.6.1 route
    /// Effects keyed from another track (`PKey`).
    pub keys: Vec<PKey>,
    /// Another track's effect is keyed from this one: keep the sound after
    /// the effects and before the fader for it (`TrackRt::kl`).
    pub key_tap: bool,
    /// The VCA faders' gain (every VCA it follows, multiplied) and their
    /// volume automation (used while playing, instead of the gain of the
    /// VCA it belongs to).
    pub vca: f32,
    pub vca_static: f32,
    pub vca_lanes: Vec<PLane>,
    // 1.6.1 mod
    /// What modulators move on this track.
    pub mods: Vec<super::modrt::PModT>,
    /// The followers this track drives (its level after its effects).
    pub follows: Vec<super::modrt::PFollow>,
    // 1.18 antic
    /// The track may be rendered ahead of the playhead (`engine::ahead`):
    /// nothing live reaches it (not armed or monitored, not a bus, no key
    /// in or out, no modulated plugin parameter, no follower, no part
    /// morphing of its plugins, no hardware insert), and for a kit output
    /// its instrument track may be too (and the other way round).
    pub ahead_ok: bool,
    /// The track whose live MIDI decides whether it is live now: its
    /// instrument track for a kit output, else itself (its place).
    pub ahead_root: usize,
    // 1.19 mix
    /// Each effect's MIX (wet share 0..1, by place in `fx`); empty when
    /// every effect is at 100 % (nothing to do).
    pub fx_mix: Vec<f32>,
}

// 1.6.1 route
/// A keyed effect: `fx` is its place in `PTrack::fx`, `src` the key
/// track's place in `Program::tracks` (processed earlier), `delay` lines
/// the key up (`Slot::process_keyed`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PKey {
    pub fx: usize,
    pub src: usize,
    pub delay: i32,
}

/// What part morphing moves.
#[derive(Clone, Copy, Debug, PartialEq, Hash)]
pub enum MTarget {
    /// A track's fader (dB), by its index in `Program::tracks`.
    Vol(usize),
    Pan(usize),
    /// A send's level (dB): track index, send.
    Send(usize, usize),
    /// Engine slot, parameter (plain value).
    Param(usize, usize),
}

/// Part morphing, compiled: every value of every target in every part,
/// and how long the glide into each part takes.
pub struct PMorph {
    pub targets: Vec<MTarget>,
    /// `parts.len()` rows of `targets.len()` values; NaN: the part leaves
    /// that target where it is.
    pub values: Vec<f32>,
    /// Per part: the glide into it (samples, 0: at once).
    pub glide: Vec<i64>,
    /// Changes when the targets do (the audio thread keeps a glide going
    /// across programs with the same targets).
    pub sig: u64,
}

impl PMorph {
    #[inline]
    pub fn value(&self, part: usize, k: usize) -> f32 {
        self.values
            .get(part * self.targets.len() + k)
            .copied()
            .unwrap_or(f32::NAN)
    }
}

/// The most targets part morphing glides (the audio thread's buffers).
pub const MAX_MORPH: usize = 4096;

pub struct PPart {
    pub start: i64,
    pub end: i64,
    pub hold: bool,
    pub change: Change,
    pub fade: usize,
}

pub struct Program {
    pub serial: u64,
    pub rate: f32,
    pub tempo: TempoMap,
    pub tracks: Vec<PTrack>,
    pub master_fx: Vec<usize>,
    /// 1.19 mix: each master effect's MIX (empty: all at 100 %).
    pub master_mix: Vec<f32>,
    pub master_vol: f32,
    pub master_lanes: Vec<PLane>,
    pub limiter: bool,
    pub ceiling: f32,
    pub looping: Option<(i64, i64)>,
    pub click_on: bool,
    pub click_out: ClickOut,
    pub click_gain: f32,
    // 1.6.4 click
    /// The click's sound, the accent's peak (the other counts are 0.6,
    /// as before 1.6.4) and the subdivision (0 off, 8, 16).
    pub click_sound: crate::model::ClickSound,
    pub click_accent: f32,
    pub click_sub: u8,
    /// The count-in plays the project too (`Click::pre_roll`).
    pub pre_roll: bool,
    pub count_in: u32,
    pub parts: Vec<PPart>,
    /// Armed instrument tracks get the MIDI input (their rt indices).
    pub armed_instruments: usize,
    /// Tracks with plugins: worth processing on worker threads when two
    /// or more.
    pub heavy: usize,
    pub end: i64,
    pub bus_bufs: Vec<[Vec<f32>; 2]>,
    /// Scratch for parameter events of one slot.
    pub events: Vec<(usize, usize, f32)>,
    /// Scratch for an instrument's notes.
    pub notes: Vec<niruaudio::plugin::Note>,
    pub master: [Vec<f32>; 2],
    /// A stem render: only the track with this id plays into the master
    /// (always directly, even when it has an output bus); every other
    /// track still feeds its sends and output busses but not the master.
    /// None: the normal mix. Set by `Host::only` (export).
    pub only: Option<u32>,
    /// HEAT and the desk model it colours with.
    pub heat: crate::model::Heat,
    pub desk: u8,
    /// Part morphing (None: no part has a snapshot).
    pub morph: Option<PMorph>,
    /// Voice cues (None: the voice is off).
    pub voice: Option<super::voice::PVoice>,
    // 1.5.0 loop
    /// How late the mix reaches the device outputs (frames): the slowest
    /// track's plugin latency, the master effects' and the limiter's
    /// look-ahead. Recordings played against the mix are moved earlier
    /// by this as well as by the device's round trip.
    pub mix_delay: usize,
    // 1.6.1 outs
    /// The cue mixes that play, and the click's gain in each (0: none).
    pub cues: [PCue; crate::cues::MAX_CUES],
    // 1.6.1 mod
    /// The modulators (empty: none, nothing of them runs).
    pub mods: Vec<super::modrt::PMod>,
    // 1.9.0 hw
    /// The hardware inserts that play (engine slots): their sends go to
    /// the device after each slice.
    pub hw: Vec<usize>,
    // 1.16 feel
    /// Tempo breathing: how many samples late the click counts at each
    /// place (None: no breathing).
    pub click_warp: Option<PLane>,
}

/// A cue mix in the program (`Program::cues`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PCue {
    pub on: bool,
    pub click: f32,
}

// 1.6.1 outs
/// Track `t`'s gains into each cue mix that plays.
fn cue_gains(p: &Project, t: &crate::model::Track) -> [(f32, f32); crate::cues::MAX_CUES] {
    let mut g = [(0.0, 0.0); crate::cues::MAX_CUES];
    if t.mute {
        return g;
    }
    for (k, c) in p.cues.iter().enumerate().take(crate::cues::MAX_CUES) {
        if !c.on {
            continue;
        }
        if let Some((db, pan)) = c.level(t.id) {
            let v = db_to_gain(db) * db_to_gain(c.db);
            let mono = t.kind == TrackKind::Audio && !t.stereo();
            let (a, b) = if mono {
                super::dsp::pan_mono(pan)
            } else {
                super::dsp::pan_stereo(pan)
            };
            let s = if t.phase { -1.0 } else { 1.0 };
            g[k] = (v * a * s, v * b * s);
        }
    }
    g
}

/// The cue mixes of `p` for the program.
/// The click accent's peak (1.6.4): the counts are 0.6 and the accent is
/// `accent_db` above them; the default is exactly the 1.0 of before.
pub fn click_accent_peak(accent_db: f32) -> f32 {
    if accent_db == crate::model::CLICK_ACCENT_DB {
        1.0
    } else {
        0.6 * db_to_gain(accent_db.clamp(0.0, crate::model::CLICK_ACCENT_MAX))
    }
}

fn cue_program(p: &Project) -> [PCue; crate::cues::MAX_CUES] {
    let mut v = [PCue::default(); crate::cues::MAX_CUES];
    for (k, c) in p.cues.iter().enumerate().take(crate::cues::MAX_CUES) {
        v[k] = PCue {
            on: c.on,
            click: if c.click { db_to_gain(c.db) } else { 0.0 },
        };
    }
    v
}

/// What the compiler needs from the control thread: where tracks and
/// slots live in the engine, and the media files.
pub trait Resolve {
    fn track_rt(&mut self, id: u32) -> Option<usize>;
    fn slot_rt(&mut self, id: u32) -> Option<usize>;
    /// The parameter index of `key` in slot `id`.
    fn param(&mut self, slot: u32, key: &str) -> Option<usize>;
    fn latency(&mut self, slot: u32) -> u32;
    fn media(&mut self, file: &str) -> Option<Arc<Media>>;
    // 1.9.0 hw
    /// A stem render's only track (it plays straight into the master).
    fn only(&self) -> Option<u32> {
        None
    }
    // 1.16 feel
    /// A/B: FEEL is heard bypassed (B) while this is set (never in a
    /// render, which makes its own host).
    fn feel_b(&self) -> bool {
        false
    }
}

fn lane_points(l: &Lane, tm: &TempoMap) -> Vec<(i64, f32)> {
    l.points
        .iter()
        .map(|&(b, v)| (tm.beat_to_sample(b).round() as i64, v))
        .collect()
}

/// The MIDI of a clip in samples.
#[cfg(test)]
pub(crate) fn clip_midi(
    c: &Clip,
    tm: &TempoMap,
    out: &mut Vec<(i64, [u8; 3])>,
    gated: &mut Vec<(i64, [u8; 3], u32)>,
) {
    clip_midi_take(c, tm, None, out, gated)
}

/// `clip_midi` with the take FEEL plays in place of the clip's own
/// (1.16 feel: loops and comps already written out).
pub(crate) fn clip_midi_take(
    c: &Clip,
    tm: &TempoMap,
    feel: Option<&MidiTake>,
    out: &mut Vec<(i64, [u8; 3])>,
    gated: &mut Vec<(i64, [u8; 3], u32)>,
) {
    // A looped clip plays its repeats (written out here, off the audio
    // thread).
    let looped = (feel.is_none() && (c.loop_len().is_some() || !c.comp.is_empty()))
        .then(|| c.played_midi())
        .flatten();
    let Some(take) = feel.or(looped.as_ref()).or(c.midi()) else {
        return;
    };
    let len = match &c.data {
        ClipData::Midi { len, .. } => *len,
        _ => return,
    };
    let end = c.start + len;
    let s = |b: f64| tm.beat_to_sample(b).round() as i64;
    for (i, n) in take.notes.iter().enumerate() {
        if n.0 >= len || n.1 <= 0.0 || n.muted() {
            continue;
        }
        let ch = n.ch();
        let chance = n.chance();
        if chance == 0 {
            continue;
        }
        let gate = (chance < 100).then(|| {
            (u32::from(chance) << 24)
                | (crate::model::chance_seed_rolled(c.id, i, n.0, c.x.reroll) & 0xff_ffff)
        });
        // A ratchet plays its hits (expanded here, off the audio thread).
        for (at, l) in n.hits() {
            if at >= len {
                break;
            }
            let on = c.start + at;
            let off = (c.start + at + l).min(end);
            let a = [0x90 | ch, n.2 & 127, n.3.clamp(1, 127)];
            let b = [0x80 | ch, n.2 & 127, 0];
            let (son, soff) = (s(on), s(off).max(s(on) + 1));
            match gate {
                None => {
                    out.push((son, a));
                    out.push((soff, b));
                }
                Some(g) => {
                    gated.push((son, a, g));
                    gated.push((soff, b, g));
                }
            }
        }
    }
    for lane in &take.cc {
        let ch = crate::smf::lane_channel(take, lane);
        for &(b, v) in &lane.points {
            if b > len {
                continue;
            }
            let at = s(c.start + b);
            let msg = crate::smf::lane_msg(lane, v, ch);
            out.push((at, msg));
        }
    }
}

/// Compile `p` for the engine.
pub fn compile(p: &Project, rate: f32, serial: u64, r: &mut dyn Resolve) -> Program {
    let tm = TempoMap::new(&p.time, rate as u32);
    // 1.16 feel: the band's takes, worked out here, off the audio thread.
    let feel = if r.feel_b() {
        None
    } else {
        crate::feel::project_map(p)
    };
    let solo = p.tracks.iter().any(|t| t.solo);
    // 1.6.1 route: a soloed VCA solos its members, a muted one mutes them.
    let vca_of = |t: &Track, f: fn(&Track) -> bool| {
        t.x.vcas.iter().any(|v| {
            p.track(*v)
                .is_some_and(|x| x.kind == TrackKind::Vca && f(x))
        })
    };
    // 1.6.2 folders: a soloed folder solos what is in it, a muted one
    // mutes it (nothing to look up in a project without folders).
    let folders = p.has_folders();
    let soloed = |t: &Track| {
        t.solo
            || (!t.x.vcas.is_empty() && vca_of(t, |x| x.solo))
            || (folders && t.x.parent.is_some() && p.soloed_by_folder(t.id))
    };
    // Busses that a soloed track reaches stay audible.
    let mut reached: Vec<u32> = Vec::new();
    if solo {
        let mut stack: Vec<u32> = p
            .tracks
            .iter()
            .filter(|t| soloed(t))
            .map(|t| t.id)
            .collect();
        while let Some(id) = stack.pop() {
            if let Some(t) = p.track(id) {
                for to in t.sends.iter().map(|s| s.to).chain(t.output) {
                    if !reached.contains(&to) {
                        reached.push(to);
                        stack.push(to);
                    }
                }
            }
        }
    }
    // Processing order: sources in project order, then busses so that a
    // bus comes after every bus that feeds it.
    let mut order: Vec<usize> = (0..p.tracks.len())
        .filter(|&i| p.tracks[i].kind != TrackKind::Bus)
        .collect();
    let busses: Vec<usize> = (0..p.tracks.len())
        .filter(|&i| p.tracks[i].kind == TrackKind::Bus)
        .collect();
    let mut placed: Vec<usize> = Vec::new();
    let mut left = busses.clone();
    while !left.is_empty() {
        let feeds = |o: usize, id: u32| {
            p.tracks[o].sends.iter().any(|s| s.to == id) || p.tracks[o].output == Some(id)
        };
        // A bus no other waiting bus plays into goes next (a cycle, which
        // the ops forbid, takes the first).
        let k = (0..left.len())
            .find(|&k| {
                let id = p.tracks[left[k]].id;
                !left.iter().any(|&o| o != left[k] && feeds(o, id))
            })
            .unwrap_or(0);
        placed.push(left.remove(k));
    }
    order.extend(placed.iter().copied());
    // 1.6.1 route + mod: VCA faders have no sound; keyed tracks after their
    // keys and followed tracks before what their followers move (one order
    // for both, `modulate::edges`).
    order.retain(|&i| p.tracks[i].kind != TrackKind::Vca);
    if p.tracks.iter().any(|t| !t.x.keys.is_empty()) || crate::modulate::has_followers(p) {
        order = crate::modulate::reorder(p, &order);
    }
    // 1.16 drums2: a KIT OUTPUTS track right after its instrument track
    // when it sits above it (it reads the instrument's outputs).
    for _ in 0..4 {
        let mut moved = false;
        for k in 0..order.len() {
            let Some(a) = p.tracks[order[k]].x.aux_from else {
                continue;
            };
            if let Some(at) = order.iter().position(|&o| p.tracks[o].id == a.track) {
                if at > k {
                    let x = order.remove(k);
                    order.insert(at, x);
                    moved = true;
                    break;
                }
            }
        }
        if !moved {
            break;
        }
    }
    let bus_of = |id: u32| busses.iter().position(|&b| p.tracks[b].id == id);

    let mut tracks = Vec::with_capacity(order.len());
    let mut lat: Vec<u32> = Vec::new();
    // 1.6.1 route: each track's chain latency (before its delay line).
    let mut chain_lat: Vec<u32> = Vec::new();
    // 1.16 drums2: each track's instrument latency (KIT OUTPUTS come out
    // right after it).
    let mut inst_lats: Vec<u32> = Vec::new();
    let mut key_before: Vec<Vec<u32>> = Vec::new();
    let mut armed_instruments = 0;
    for &i in &order {
        let t = &p.tracks[i];
        let Some(rt) = r.track_rt(t.id) else { continue };
        let mut gens = Vec::new();
        let mut fx = Vec::new();
        let mut fx_mix: Vec<f32> = Vec::new();
        let mut latency = 0;
        // 1.6.1 route: keyed effects (place in `fx`, key track, the
        // latency before it in the chain).
        let inst_lat = t.instrument.as_ref().map(|s| r.latency(s.id)).unwrap_or(0);
        let mut keyed: Vec<(usize, u32, u32)> = Vec::new();
        for s in t.fx.iter().filter(|s| !s.bypass) {
            let Some(idx) = r.slot_rt(s.id) else { continue };
            let gen = crate::plugins::find(&s.plugin).is_some_and(|e| e.note_output);
            if gen && t.kind == TrackKind::Instrument {
                gens.push(idx);
            } else {
                if let Some(k) = t.x.keys.iter().find(|k| k.slot == s.id) {
                    keyed.push((fx.len(), k.from, inst_lat + latency));
                }
                fx.push(idx);
                fx_mix.push(p.fx_mix_of(s.id));
                latency += r.latency(s.id);
            }
        }
        let instrument = t
            .instrument
            .as_ref()
            .filter(|s| !s.bypass)
            .and_then(|s| r.slot_rt(s.id));
        if let Some(s) = t.instrument.as_ref() {
            latency += r.latency(s.id);
        }
        let mut midi = Vec::new();
        let mut gated = Vec::new();
        let mut audio = Vec::new();
        for c in t.clips.iter().filter(|c| !c.mute) {
            match &c.data {
                ClipData::Midi { .. } => clip_midi_take(
                    c,
                    &tm,
                    feel.as_ref().and_then(|f| f.clips.get(&c.id)),
                    &mut midi,
                    &mut gated,
                ),
                ClipData::Audio { .. } => audio_pclips(c, &tm, &mut |f| r.media(f), &mut audio),
            }
        }
        // 1.16 drumlayers: the MIDI of the track it plays (KIT TO
        // TRACKS), with that track's FEEL and TIME OFFSET; this track's
        // own offset comes on top below.
        if let Some(src) = t.x.midi_from.and_then(|s| p.track(s)) {
            let at = midi.len();
            let gat = gated.len();
            for c in src.clips.iter().filter(|c| !c.mute && c.is_midi()) {
                clip_midi_take(
                    c,
                    &tm,
                    feel.as_ref().and_then(|f| f.clips.get(&c.id)),
                    &mut midi,
                    &mut gated,
                );
            }
            let so = crate::model::time_offset_samples(src.x.time_offset_ms, rate);
            if so != 0 {
                for e in midi[at..].iter_mut() {
                    e.0 += so;
                }
                for e in gated[gat..].iter_mut() {
                    e.0 += so;
                }
            }
        }
        track_xfades(t, p, &tm, &mut audio);
        // 1.7.0 timing: TIME OFFSET moves the notes and the clips (the
        // whole track, so its crossfades stay as they are). Earlier is
        // read ahead: the events and clips simply start before their
        // place, so realtime and offline play it the same.
        let off = crate::model::time_offset_samples(t.x.time_offset_ms, rate);
        if off != 0 {
            for e in midi.iter_mut() {
                e.0 += off;
            }
            for e in gated.iter_mut() {
                e.0 += off;
            }
            for c in audio.iter_mut() {
                c.start += off;
            }
        }
        // Offs before ons at the same sample, so a repeated key restarts.
        midi.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| ((a.1[0] & 0xf0) == 0x90).cmp(&((b.1[0] & 0xf0) == 0x90)))
        });
        gated.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| ((a.1[0] & 0xf0) == 0x90).cmp(&((b.1[0] & 0xf0) == 0x90)))
        });
        let mut lanes = Vec::new();
        for l in t.automation.iter().filter(|l| l.on && !l.points.is_empty()) {
            let target = match &l.target {
                Target::Volume => PTarget::Volume,
                Target::Pan => PTarget::Pan,
                Target::Send(k) => PTarget::Send(*k),
                Target::Param(slot, key) => {
                    let (Some(s), Some(k)) = (r.slot_rt(*slot), r.param(*slot, key)) else {
                        continue;
                    };
                    PTarget::Param(s, k)
                }
            };
            lanes.push(PLane {
                target,
                points: lane_points(l, &tm),
                db: matches!(target, PTarget::Volume | PTarget::Send(_)),
            });
        }
        let vca_mute = !t.x.vcas.is_empty() && vca_of(t, |x| x.mute);
        let folder_mute = folders && t.x.parent.is_some() && p.muted_by_folder(t.id);
        // 1.16 drums2: a piece track of ONE MIDI TRACK follows its MIDI
        // track's mute and solo too (muting the MIDI track mutes the kit;
        // soloing it solos the kit).
        let src = t.x.midi_from.and_then(|s| p.track(s));
        // KIT OUTPUTS: an output track follows its instrument track's
        // mute and solo the same way.
        let kit = t.x.aux_from.and_then(|a| p.track(a.track));
        let muted_src = |s: &Track| {
            s.mute
                || (!s.x.vcas.is_empty() && vca_of(s, |x| x.mute))
                || (folders && s.x.parent.is_some() && p.muted_by_folder(s.id))
        };
        let src_mute = src.is_some_and(|s| muted_src(s)) || kit.is_some_and(|s| muted_src(s));
        let src_solo = src.is_some_and(|s| soloed(s)) || kit.is_some_and(|s| soloed(s));
        let audible = !t.mute
            && !vca_mute
            && !folder_mute
            && !src_mute
            && (!solo
                || soloed(t)
                || src_solo
                || (t.kind == TrackKind::Bus && reached.contains(&t.id)));
        let input = if t.kind == TrackKind::Audio {
            let a = t.input.audio.first().copied().unwrap_or(0) as usize;
            let b = t
                .input
                .audio
                .get(1)
                .copied()
                .map(|v| v as usize)
                .unwrap_or(a);
            Some((a, b))
        } else {
            None
        };
        let armed = t.arm && t.kind != TrackKind::Bus;
        if armed && t.kind == TrackKind::Instrument {
            armed_instruments += 1;
        }
        // 1.6.1 route: a key from a track (not a bus) into a track is lined
        // up here: the later one waits for the earlier (a delay before the
        // effect counts as this track's latency, so the rest follow).
        let mut pkeys = Vec::new();
        let mut added = 0u32;
        for &(at, from, before) in &keyed {
            let Some(src) = tracks.iter().position(|x: &PTrack| x.id == from) else {
                continue;
            };
            let before = before + added;
            let delay = if t.kind != TrackKind::Bus && tracks[src].bus.is_none() {
                let d = before as i64 - chain_lat[src] as i64;
                if d < 0 {
                    added += (-d) as u32;
                }
                d.clamp(-(KEY_MAX as i64), KEY_MAX as i64) as i32
            } else {
                // Lined up below, once the slowest track is known.
                i32::MIN
            };
            pkeys.push((PKey { fx: at, src, delay }, before));
        }
        latency += added;
        // 1.16 drums2: a kit output's sound has its instrument's latency
        // before its own chain (so close and room stay lined up with the
        // instrument track's other outputs).
        let mut aux_src = None;
        if let Some(a) = t.x.aux_from.filter(|_| t.kind == TrackKind::Audio) {
            if let Some(j) = tracks.iter().position(|x: &PTrack| x.id == a.track) {
                if let Some(si) = tracks[j].instrument {
                    aux_src = Some((si, a.out as usize, j));
                    latency += inst_lats[j];
                }
            }
        }
        inst_lats.push(if instrument.is_some() { inst_lat } else { 0 });
        chain_lat.push(latency);
        lat.push(if t.kind == TrackKind::Bus { 0 } else { latency });
        tracks.push(PTrack {
            id: t.id,
            rt,
            meter: i,
            kind: t.kind,
            bus: if t.kind == TrackKind::Bus {
                bus_of(t.id)
            } else {
                None
            },
            instrument,
            gens,
            fx,
            midi,
            gated,
            audio,
            input,
            armed,
            aux_src: aux_src.map(|(si, k, _)| (si, k)),
            live_from: src.map(|s| s.id).unwrap_or(t.id),
            live_armed: match src {
                Some(s) => s.arm && s.kind != TrackKind::Bus,
                None => armed,
            },
            monitor: match t.monitor {
                Monitor::On => true,
                Monitor::Off => false,
                Monitor::Auto => armed,
            },
            auto_mon: t.monitor == Monitor::Auto,
            trim: db_to_gain(t.gain_db),
            vol: db_to_gain(t.volume_db),
            pan: t.pan,
            mono: t.kind == TrackKind::Audio && !t.stereo(),
            audible,
            phase: t.phase,
            sends: t
                .sends
                .iter()
                .filter_map(|s| bus_of(s.to).map(|b| (b, db_to_gain(s.level_db), s.pre)))
                .collect(),
            out: t.output.and_then(bus_of),
            cue: cue_gains(p, t),
            // In a cue that plays (muted too, so a mute fades it out).
            cue_any: p
                .cues
                .iter()
                .take(crate::cues::MAX_CUES)
                .any(|c| c.on && c.level(t.id).is_some()),
            lanes,
            delay: 0,
            morph_vol: None,
            morph_pan: None,
            morph_sends: Vec::new(),
            morph_params: Vec::new(),
            wait: 0,
            keys: pkeys.iter().map(|(k, _)| *k).collect(),
            key_tap: false,
            vca: vca_gain(p, t, |x| db_to_gain(x.volume_db)),
            vca_static: vca_gain(p, t, |x| {
                if x.lane(&Target::Volume)
                    .is_some_and(|l| l.on && !l.points.is_empty())
                {
                    1.0
                } else {
                    db_to_gain(x.volume_db)
                }
            }),
            vca_lanes: vca_lanes(p, t, &tm),
            mods: Vec::new(),
            follows: Vec::new(),
            ahead_ok: false,
            ahead_root: 0,
            fx_mix: if fx_mix.iter().all(|m| *m >= 1.0) {
                Vec::new()
            } else {
                fx_mix
            },
        });
        key_before.push(pkeys.iter().map(|(_, b)| *b).collect());
    }
    // 1.9.0 hw: a bus's own latency (a hardware insert on a drum bus)
    // counts for the tracks that play through it: their path to the
    // master is lined up, not only their own chains. Without latency on
    // any bus this is what it always was.
    let only = r.only();
    if chain_lat
        .iter()
        .zip(tracks.iter())
        .any(|(l, t)| *l > 0 && t.bus.is_some())
    {
        let ids: Vec<u32> = tracks.iter().map(|t| t.id).collect();
        for i in 0..tracks.len() {
            if tracks[i].bus.is_some() || only == Some(tracks[i].id) {
                continue;
            }
            let mut out = p.track(tracks[i].id).and_then(|t| t.output);
            let mut hops = 0;
            while let (Some(b), true) = (out, hops < 64) {
                if let Some(j) = ids.iter().position(|x| *x == b) {
                    lat[i] += chain_lat[j];
                }
                out = p.track(b).and_then(|t| t.output);
                hops += 1;
            }
        }
    }
    let most = lat.iter().copied().max().unwrap_or(0);
    for (t, l) in tracks.iter_mut().zip(lat) {
        if t.kind != TrackKind::Bus {
            t.delay = (most - l) as usize;
        }
    }
    // A bus waits for the last earlier track that feeds it (sends or
    // output, whatever a stem render does with the output).
    for i in 0..tracks.len() {
        let Some(b) = tracks[i].bus else { continue };
        tracks[i].wait = (0..i)
            .rev()
            .find(|&j| tracks[j].out == Some(b) || tracks[j].sends.iter().any(|s| s.0 == b))
            .map(|j| j + 1)
            .unwrap_or(0);
    }
    // 1.16 drums2: a kit output waits for its instrument track.
    for i in 0..tracks.len() {
        if let Some((si, _)) = tracks[i].aux_src {
            if let Some(j) = (0..i).find(|&j| tracks[j].instrument == Some(si)) {
                tracks[i].wait = tracks[i].wait.max(j + 1);
            }
        }
    }
    // 1.6.1 route: keys. A bus hears its input `most` late (its feeders are
    // lined up to the slowest track): a key from or into a bus is lined up
    // with that; a key from a bus into a track can only be delayed, never
    // made earlier, so it may come late when a track's plugins delay.
    for i in 0..tracks.len() {
        for k in 0..tracks[i].keys.len() {
            let key = tracks[i].keys[k];
            tracks[key.src].key_tap = true;
            tracks[i].wait = tracks[i].wait.max(key.src + 1);
            if key.delay == i32::MIN {
                let base = |t: &PTrack| if t.bus.is_some() { most as i64 } else { 0 };
                let at = base(&tracks[i]) + key_before[i][k] as i64;
                let from = base(&tracks[key.src]) + chain_lat[key.src] as i64;
                let d = (at - from).clamp(0, KEY_MAX as i64) as i32;
                tracks[i].keys[k].delay = if tracks[i].bus.is_some() {
                    (at - from).clamp(-(KEY_MAX as i64), KEY_MAX as i64) as i32
                } else {
                    d
                };
            }
        }
    }
    let mods = compile_mods(p, rate, &mut tracks, r);
    let heavy = tracks
        .iter()
        .filter(|t| t.instrument.is_some() || !t.fx.is_empty() || !t.gens.is_empty())
        .count();
    let master_on: Vec<(usize, f32)> = p
        .master
        .fx
        .iter()
        .filter(|s| !s.bypass)
        .filter_map(|s| r.slot_rt(s.id).map(|i| (i, p.fx_mix_of(s.id))))
        .collect();
    let master_fx = master_on.iter().map(|x| x.0).collect();
    let master_mix = if master_on.iter().all(|x| x.1 >= 1.0) {
        Vec::new()
    } else {
        master_on.iter().map(|x| x.1).collect()
    };
    let master_lat: usize = p
        .master
        .fx
        .iter()
        .filter(|s| !s.bypass)
        .map(|s| r.latency(s.id) as usize)
        .sum();
    let mix_delay = most as usize + master_lat + super::dsp::limiter_look(rate);
    let mut master_lanes = Vec::new();
    for l in p.master.automation.iter().filter(|l| l.on) {
        let target = match &l.target {
            Target::Volume => PTarget::Volume,
            Target::Param(slot, key) => match (r.slot_rt(*slot), r.param(*slot, key)) {
                (Some(s), Some(k)) => PTarget::Param(s, k),
                _ => continue,
            },
            _ => continue,
        };
        master_lanes.push(PLane {
            target,
            points: lane_points(l, &tm),
            db: target == PTarget::Volume,
        });
    }
    let s = |b: f64| tm.beat_to_sample(b).round() as i64;
    let looping = (p.looping.on && p.looping.end > p.looping.start + 1e-6)
        .then(|| (s(p.looping.start), s(p.looping.end)));
    let parts = p
        .parts
        .iter()
        .map(|q| PPart {
            start: s(q.start),
            end: s(q.end),
            hold: q.hold,
            change: q.change,
            fade: (q.fade_ms as f32 * rate / 1000.0) as usize,
        })
        .collect();
    let end = s(p.end_beat(&tm));
    let morph = compile_morph(p, &tm, &mut tracks, r);
    let cues = cue_program(p);
    let voice = super::voice::compile(p, &tm, rate);
    let hw = hw_slots(p, r);
    mark_ahead(&mut tracks, &hw);
    let buf = || [vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]];
    // 1.16 feel: the click follows the band's tempo breathing.
    let click_warp = feel.as_ref().filter(|f| !f.warp.is_empty()).map(|f| PLane {
        target: PTarget::Volume,
        points: crate::feel::warp_samples(f, &tm),
        db: false,
    });
    Program {
        morph,
        voice,
        serial,
        rate,
        tracks,
        master_fx,
        master_mix,
        master_vol: db_to_gain(p.master.volume_db),
        heat: p.master.heat,
        desk: p.master.desk,
        master_lanes,
        limiter: p.master.limiter,
        ceiling: db_to_gain(p.master.ceiling_db),
        looping,
        // 1.20 free time: no click while FREE TIME records.
        click_on: p.click.sounds(),
        click_out: p.click.out,
        click_gain: db_to_gain(p.click.volume_db),
        click_sound: p.click.sound,
        click_accent: click_accent_peak(p.click.accent_db),
        click_sub: p.click.sub,
        count_in: p.click.count_in,
        pre_roll: p.click.pre_roll,
        parts,
        armed_instruments,
        heavy,
        end,
        bus_bufs: (0..busses.len()).map(|_| buf()).collect(),
        events: Vec::with_capacity(BLOCK / AUTO_STEP * 64 + 64),
        notes: Vec::with_capacity(2048),
        master: buf(),
        tempo: tm,
        only: None,
        mix_delay,
        cues,
        mods,
        hw,
        click_warp,
    }
}

// 1.18 antic
/// Which tracks may be rendered ahead (`PTrack::ahead_ok`, `ahead_root`).
/// A kit output and its instrument track are rendered together (the
/// output reads the instrument's extra outputs in the same slice), so
/// either both may or neither does.
pub fn mark_ahead(tracks: &mut [PTrack], hw: &[usize]) {
    let n = tracks.len();
    for i in 0..n {
        let t = &tracks[i];
        let chain = || t.gens.iter().chain(t.instrument.iter()).chain(t.fx.iter());
        let ok = matches!(t.kind, TrackKind::Audio | TrackKind::Instrument)
            && t.bus.is_none()
            && !t.armed
            && !t.monitor
            && !t.live_armed
            && t.keys.is_empty()
            && !t.key_tap
            && t.follows.is_empty()
            && t.morph_params.is_empty()
            && !t
                .mods
                .iter()
                .any(|m| matches!(m.target, PTarget::Param(..)))
            && !chain().any(|s| hw.contains(s));
        let root = t
            .aux_src
            .and_then(|(si, _)| (0..i).find(|&j| tracks[j].instrument == Some(si)))
            .unwrap_or(i);
        tracks[i].ahead_ok = ok;
        tracks[i].ahead_root = root;
    }
    // A kit output without its instrument track (or the other way) and
    // every output of an instrument that must stay live stay live.
    for _ in 0..2 {
        for i in 0..n {
            let root = tracks[i].ahead_root;
            if root != i && tracks[i].aux_src.is_some() {
                let both = tracks[i].ahead_ok && tracks[root].ahead_ok;
                tracks[i].ahead_ok = both;
                tracks[root].ahead_ok = both;
            } else if tracks[i].aux_src.is_some() && root == i {
                tracks[i].ahead_ok = false;
            }
        }
    }
}

// 1.9.0 hw
/// The engine slots of `p`'s hardware inserts that play (not bypassed).
fn hw_slots(p: &Project, r: &mut dyn Resolve) -> Vec<usize> {
    crate::hwinsert::inserts(p)
        .into_iter()
        .filter(|(_, s)| !s.bypass)
        .filter_map(|(_, s)| r.slot_rt(s.id))
        .collect()
}

/// 1.6.1 mod: the modulators that are on, with their targets put on the
/// tracks they move and their followers on the tracks they follow.
fn compile_mods(
    p: &Project,
    rate: f32,
    tracks: &mut [PTrack],
    r: &mut dyn Resolve,
) -> Vec<super::modrt::PMod> {
    use super::modrt::{PFollow, PKind, PMod, PModT};
    use crate::modulate::{ModKind, Rate, MAX_MODS, MAX_STEPS};
    let mut out = Vec::new();
    for m in p.mods.iter().filter(|m| m.on && !m.targets.is_empty()) {
        if out.len() >= MAX_MODS {
            break;
        }
        let j = out.len();
        let kind = match &m.kind {
            ModKind::Lfo {
                shape,
                rate: rt,
                phase,
                seed,
            } => {
                let (hz, beats) = match rt {
                    Rate::Hz(h) => (Some(h.max(0.0) as f64), 1.0),
                    Rate::Beats(b) => (None, b.max(1e-3)),
                };
                PKind::Lfo {
                    shape: *shape,
                    hz,
                    beats,
                    phase: *phase as f64,
                    seed: *seed,
                }
            }
            ModKind::Drift { secs, seed } => PKind::Drift {
                secs: *secs,
                seed: *seed,
            },
            ModKind::Steps {
                steps,
                beats,
                glide,
            } => {
                let mut values = [0.0f32; MAX_STEPS];
                let n = steps.len().clamp(1, MAX_STEPS);
                for (k, v) in steps.iter().take(n).enumerate() {
                    values[k] = v.clamp(-1.0, 1.0);
                }
                PKind::Steps {
                    values,
                    n,
                    beats: beats.max(1e-3),
                    glide: *glide,
                }
            }
            ModKind::Follower {
                source,
                attack_ms,
                release_ms,
                gain_db,
                invert,
            } => {
                let Some(s) = tracks.iter().position(|t| t.id == *source) else {
                    continue;
                };
                let (att, rel) = crate::modulate::follower_coefs(*attack_ms, *release_ms, rate);
                tracks[s].follows.push(PFollow {
                    m: j,
                    att,
                    rel,
                    gain_db: *gain_db,
                    invert: *invert,
                });
                // Every track it moves waits for the followed one.
                for t in &m.targets {
                    if let Some(k) = tracks.iter().position(|x| x.id == t.track) {
                        if k > s {
                            tracks[k].wait = tracks[k].wait.max(s + 1);
                        }
                    }
                }
                PKind::Follow
            }
        };
        for t in &m.targets {
            let Some(k) = tracks.iter().position(|x| x.id == t.track) else {
                continue;
            };
            let target = match &t.target {
                Target::Volume => PTarget::Volume,
                Target::Pan => PTarget::Pan,
                Target::Send(i) => PTarget::Send(*i),
                Target::Param(slot, key) => {
                    let (Some(s), Some(i)) = (r.slot_rt(*slot), r.param(*slot, key)) else {
                        continue;
                    };
                    PTarget::Param(s, i)
                }
            };
            tracks[k].mods.push(PModT {
                m: j,
                target,
                depth: t.depth.clamp(-1.0, 1.0),
            });
        }
        out.push(PMod { id: m.id, kind });
    }
    out
}

/// Part morphing: the targets the snapshots name (faders, pans, sends
/// and continuous plugin parameters of the tracks), each part's value
/// for each (a part without a snapshot: the faders as they stand and the
/// parameters left alone), and the glide lengths. Targets that are the
/// same in every part are left out.
fn compile_morph(
    p: &Project,
    tm: &TempoMap,
    tracks: &mut [PTrack],
    r: &mut dyn Resolve,
) -> Option<PMorph> {
    let snaps: Vec<&Snapshot> = p.scenes.iter().filter_map(|s| s.snap.as_ref()).collect();
    if snaps.is_empty() || p.parts.is_empty() {
        return None;
    }
    let mut targets: Vec<MTarget> = Vec::new();
    // (target, base value or NaN, snapshot lookup)
    enum Src {
        Vol(u32),
        Pan(u32),
        Send(u32, usize),
        Param(u32, String),
    }
    let mut srcs: Vec<(f32, Src)> = Vec::new();
    for (ti, pt) in tracks.iter_mut().enumerate() {
        let Some(t) = p.track(pt.id) else { continue };
        if !snaps.iter().any(|s| s.tracks.iter().any(|x| x.id == t.id)) {
            continue;
        }
        pt.morph_vol = Some(targets.len());
        targets.push(MTarget::Vol(ti));
        srcs.push((t.volume_db, Src::Vol(t.id)));
        pt.morph_pan = Some(targets.len());
        targets.push(MTarget::Pan(ti));
        srcs.push((t.pan, Src::Pan(t.id)));
        pt.morph_sends = Vec::new();
        for (k, snd) in t.sends.iter().enumerate() {
            pt.morph_sends.push(Some(targets.len()));
            targets.push(MTarget::Send(ti, k));
            srcs.push((snd.level_db, Src::Send(t.id, k)));
        }
        let slots: Vec<u32> = t
            .instrument
            .iter()
            .chain(t.fx.iter())
            .filter(|s| !s.bypass)
            .map(|s| s.id)
            .collect();
        let mut keys: Vec<(u32, &str)> = Vec::new();
        for s in &snaps {
            for (slot, key, _) in &s.params {
                if slots.contains(slot) && !keys.iter().any(|k| k.0 == *slot && k.1 == key) {
                    keys.push((*slot, key));
                }
            }
        }
        for (slot, key) in keys {
            let (Some(si), Some(pi)) = (r.slot_rt(slot), r.param(slot, key)) else {
                continue;
            };
            pt.morph_params.push((si, pi, targets.len()));
            targets.push(MTarget::Param(si, pi));
            srcs.push((f32::NAN, Src::Param(slot, key.to_string())));
        }
    }
    if targets.is_empty() || targets.len() > MAX_MORPH {
        for pt in tracks.iter_mut() {
            pt.morph_vol = None;
            pt.morph_pan = None;
            pt.morph_sends.clear();
            pt.morph_params.clear();
        }
        return None;
    }
    let mut values = Vec::with_capacity(p.parts.len() * targets.len());
    let mut glide = Vec::with_capacity(p.parts.len());
    for part in &p.parts {
        let scene = p.scene(part.id);
        let snap = scene.and_then(|s| s.snap.as_ref());
        for (base, src) in &srcs {
            let v = snap.and_then(|s| match src {
                Src::Vol(id) => s.tracks.iter().find(|x| x.id == *id).map(|x| x.volume_db),
                Src::Pan(id) => s.tracks.iter().find(|x| x.id == *id).map(|x| x.pan),
                Src::Send(id, k) => s
                    .tracks
                    .iter()
                    .find(|x| x.id == *id)
                    .and_then(|x| x.sends.get(*k).copied()),
                Src::Param(slot, key) => s
                    .params
                    .iter()
                    .find(|x| x.0 == *slot && x.1 == *key)
                    .map(|x| x.2),
            });
            values.push(v.unwrap_or(*base));
        }
        let bars = scene.map(|s| s.morph_bars).unwrap_or(0) as f64;
        let g = if bars > 0.0 && !tm.free {
            let len = tm.bar_len(part.start) * bars;
            (tm.beat_to_sample(part.start + len) - tm.beat_to_sample(part.start)).round() as i64
        } else {
            0
        };
        glide.push(g);
    }
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    targets.hash(&mut h);
    p.parts.len().hash(&mut h);
    Some(PMorph {
        targets,
        values,
        glide,
        sig: h.finish(),
    })
}

/// A simple resolver over maps (tests, offline render).
#[derive(Default)]
pub struct Maps {
    pub tracks: HashMap<u32, usize>,
    pub slots: HashMap<u32, (usize, &'static crate::plugins::Entry, u32)>,
    pub media: HashMap<String, Arc<Media>>,
    pub dir: std::path::PathBuf,
}

impl Resolve for Maps {
    fn track_rt(&mut self, id: u32) -> Option<usize> {
        self.tracks.get(&id).copied()
    }
    fn slot_rt(&mut self, id: u32) -> Option<usize> {
        self.slots.get(&id).map(|s| s.0)
    }
    fn param(&mut self, slot: u32, key: &str) -> Option<usize> {
        self.slots.get(&slot).and_then(|s| s.1.param(key))
    }
    fn latency(&mut self, slot: u32) -> u32 {
        self.slots.get(&slot).map(|s| s.2).unwrap_or(0)
    }
    fn media(&mut self, file: &str) -> Option<Arc<Media>> {
        if let Some(m) = self.media.get(file) {
            return Some(m.clone());
        }
        let m = Arc::new(Media::open(&self.dir.join(file)).ok()?);
        self.media.insert(file.to_string(), m.clone());
        Some(m)
    }
}

/// The engine clips of one model audio clip: comp sections, loop repeats
/// or the clip itself (shared by the program and GLUE, 1.6.2).
pub fn audio_pclips(
    c: &Clip,
    tm: &TempoMap,
    media_of: &mut dyn FnMut(&str) -> Option<Arc<Media>>,
    audio: &mut Vec<PClip>,
) {
    let ClipData::Audio {
        frames,
        fade_in,
        fade_out,
        gain_db,
        fade_curve,
        ext,
        ..
    } = &c.data
    else {
        return;
    };
    let ClipData::Audio { takes, .. } = &c.data else {
        return;
    };
    let start = tm.beat_to_sample(c.start).round() as i64;
    if !c.comp.is_empty() && c.x.v >= 1 {
        // A 1.4.1 comp: each boundary its own crossfade.
        for s in crate::comp::audio_sections_v1(c, tm.rate) {
            let Some(take) = takes.get(s.take) else {
                continue;
            };
            let Some(media) = media_of(&take.file) else {
                continue;
            };
            audio.push(PClip {
                start: start + s.off as i64,
                frames: s.len,
                src: take.src + s.off,
                media,
                gain: db_to_gain(*gain_db),
                fade_in: s.fade_in,
                fade_out: s.fade_out,
                curve: *fade_curve,
                clip: c.id,
                env: ext.env.clone(),
                eoff: s.off,
                stereo: ext.stereo,
                flip: ext.flip,
                xin: s.xin,
                xout_at: s.len - s.xout,
                xout: s.xout,
                xcurve: s.cout,
                xin_curve: s.cin,
            });
        }
        return;
    }
    if !c.comp.is_empty() {
        // A comp: one engine clip per section, crossfaded.
        let xf = (crate::comp::XFADE_S * tm.rate).round() as u64;
        for (off, len, k, fi, fo) in crate::comp::audio_sections(c, xf) {
            let Some(take) = takes.get(k) else { return };
            let Some(media) = media_of(&take.file) else {
                continue;
            };
            audio.push(PClip {
                start: start + off as i64,
                frames: len,
                src: take.src + off,
                media,
                gain: db_to_gain(*gain_db),
                fade_in: fi,
                fade_out: fo,
                curve: *fade_curve,
                clip: c.id,
                env: ext.env.clone(),
                eoff: off,
                stereo: ext.stereo,
                flip: ext.flip,
                xin: 0,
                xout_at: 0,
                xout: 0,
                xcurve: ext.xcurve(),
                xin_curve: ext.xcurve(),
            });
        }
        return;
    }
    let Some(take) = c.audio() else { return };
    let Some(media) = media_of(&take.file) else {
        return;
    };
    // A looped clip plays its source window again: one
    // engine clip per repeat (the fades at the clip's ends).
    let segs = crate::audioedit::segments(*frames, crate::audioedit::audio_loop(c));
    let last = segs.len().saturating_sub(1);
    for (k, (off, len, ph)) in segs.into_iter().enumerate() {
        audio.push(PClip {
            start: start + off as i64,
            frames: len,
            src: take.src + ph,
            media: media.clone(),
            gain: db_to_gain(*gain_db),
            fade_in: if k == 0 { (*fade_in).min(len) } else { 0 },
            fade_out: if k == last { (*fade_out).min(len) } else { 0 },
            curve: *fade_curve,
            clip: c.id,
            // The envelope runs over the whole looped clip
            // (clip frames), not again in every repeat.
            env: ext.env.clone(),
            eoff: off,
            stereo: ext.stereo,
            flip: ext.flip,
            xin: 0,
            xout_at: 0,
            xout: 0,
            xcurve: ext.xcurve(),
            xin_curve: ext.xcurve(),
        });
    }
}

/// A track's automatic crossfades and clips on top (`Project::xfades`,
/// `Project::on_top`) over its engine clips.
pub fn track_xfades(t: &Track, p: &Project, tm: &TempoMap, audio: &mut Vec<PClip>) {
    if p.xfades || p.on_top {
        let cap = |id: u32| {
            t.clip(id).and_then(|c| match &c.data {
                ClipData::Audio { ext, .. } => ext.xfade,
                _ => None,
            })
        };
        // A clip wholly inside another plays on top of it (1.4.1).
        let inner = p
            .on_top
            .then(|| ((crate::comp::XF_DEFAULT_MS as f64 / 1000.0) * tm.rate).round() as u64);
        if let Some(n) = inner {
            on_top(audio, &cap, n);
        }
        if p.xfades {
            crossfade(audio, cap);
        }
    }
}

/// Every clip wholly inside another (on other model clips) cuts that one
/// in two around it: the part before plays into it over `n` frames (or
/// its crossfade cap), the part after comes back over the same at its
/// end. The crossfades are set here (the automatic ones then leave them).
pub fn on_top(audio: &mut Vec<PClip>, cap: &impl Fn(u32) -> Option<u64>, n: u64) {
    for _ in 0..1024 {
        let mut hit = None;
        'find: for a in 0..audio.len() {
            for b in 0..audio.len() {
                let (ca, cb) = (&audio[a], &audio[b]);
                if a == b || ca.clip == cb.clip || cb.frames < 4 {
                    continue;
                }
                if cb.start >= ca.start && cb.end() < ca.end() && cb.start < ca.end() {
                    hit = Some((a, b));
                    break 'find;
                }
            }
        }
        let Some((a, b)) = hit else { return };
        let len = cap(audio[b].clip)
            .unwrap_or(n)
            .min(audio[b].frames / 2)
            .max(1);
        let (bs, be) = (audio[b].start, audio[b].end());
        let curve = audio[b].xcurve;
        // The inner clip fades in and out over `len`.
        {
            let ib = &mut audio[b];
            ib.xin = len;
            ib.xin_curve = curve;
            ib.xout_at = ib.frames - len;
            ib.xout = len;
        }
        let ca = audio[a].clone();
        // The part after: from `len` before the inner clip's end.
        let from = (be - len as i64 - ca.start).max(0) as u64;
        let mut after = ca.clone();
        after.start = ca.start + from as i64;
        after.frames = ca.frames - from;
        after.src = ca.src + from;
        after.eoff = ca.eoff + from;
        after.fade_in = 0;
        after.xin = len.min(after.frames);
        after.xin_curve = curve;
        if ca.xout > 0 {
            if ca.xout_at >= from {
                after.xout_at = ca.xout_at - from;
            } else {
                after.xout = 0;
            }
        }
        // The part before: up to `len` after the inner clip's start.
        let keep = (bs + len as i64 - ca.start).max(0) as u64;
        let first = &mut audio[a];
        if bs <= ca.start {
            // The inner clip covers its start: nothing before.
            *first = after;
            continue;
        }
        first.frames = keep.min(ca.frames);
        first.fade_out = 0;
        let at = (bs - ca.start) as u64;
        if !(first.xout > 0 && first.xout_at < at) {
            first.xout_at = at;
            first.xout = len.min(first.frames - at);
            first.xcurve = curve;
        }
        audio.push(after);
    }
}

/// Automatic crossfades on a track's engine clips: where a clip starts
/// inside an earlier one (of another model clip) and plays on past its
/// end, the earlier one fades out and the later one in over the overlap
/// (at most `cap(later clip)` frames); after the crossfade only the later
/// one plays. A clip that lies wholly inside another is left alone (both
/// play, as before).
pub fn crossfade(audio: &mut [PClip], cap: impl Fn(u32) -> Option<u64>) {
    let mut idx: Vec<usize> = (0..audio.len()).collect();
    idx.sort_by_key(|&i| (audio[i].start, i));
    for w in 0..idx.len() {
        let b = idx[w];
        // The latest earlier clip this one starts inside.
        let mut best: Option<usize> = None;
        for &a in &idx[..w] {
            let (ca, cb) = (&audio[a], &audio[b]);
            if ca.clip == cb.clip || ca.end() <= cb.start || ca.end() >= cb.end() {
                continue;
            }
            if best.is_none_or(|x| audio[x].start <= ca.start) {
                best = Some(a);
            }
        }
        let Some(a) = best else { continue };
        let over = (audio[a].end() - audio[b].start) as u64;
        let len = cap(audio[b].clip).map(|c| c.min(over)).unwrap_or(over);
        if len == 0 {
            continue;
        }
        let at = (audio[b].start - audio[a].start) as u64;
        let curve = audio[b].xcurve;
        let ca = &mut audio[a];
        if ca.xout > 0 && ca.xout_at <= at {
            // An earlier crossfade out of it already ends it.
            continue;
        }
        ca.xout_at = at;
        ca.xout = len;
        // 1.4 gave a clip's crossfade in the shape of its crossfade out
        // (one field): kept where the two were the same, so 1.4 projects
        // render bit for bit as they did.
        if ca.xin_curve == ca.xcurve {
            ca.xin_curve = curve;
        }
        ca.xcurve = curve;
        audio[b].xin = len;
    }
}

// 1.6.1 route
/// The most a key (or a keyed track) is delayed to line them up.
pub const KEY_MAX: usize = crate::plugins::KEY_DELAY - 1;

/// The VCA faders' gain for track `t`: `g` of every VCA it follows,
/// multiplied (1.0 when it follows none).
fn vca_gain(p: &Project, t: &Track, g: impl Fn(&Track) -> f32) -> f32 {
    let mut v = 1.0;
    for id in &t.x.vcas {
        if let Some(x) = p.track(*id).filter(|x| x.kind == TrackKind::Vca) {
            v *= g(x);
        }
    }
    v
}

/// The volume automation of the VCA faders track `t` follows.
fn vca_lanes(p: &Project, t: &Track, tm: &TempoMap) -> Vec<PLane> {
    t.x.vcas
        .iter()
        .filter_map(|id| p.track(*id).filter(|x| x.kind == TrackKind::Vca))
        .filter_map(|x| x.lane(&Target::Volume))
        .filter(|l| l.on && !l.points.is_empty())
        .map(|l| PLane {
            target: PTarget::Volume,
            points: lane_points(l, tm),
            db: true,
        })
        .collect()
}

#[cfg(test)]
mod note_mute_tests {
    use super::*;

    /// A muted note (1.4) is kept in the clip but never sent.
    #[test]
    fn a_muted_note_never_plays() {
        let mut muted = Note(1.0, 1.0, 64, 100, 2);
        muted.set_muted(true);
        let c = Clip {
            id: 1,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                len: 4.0,
                takes: vec![MidiTake {
                    notes: vec![Note(0.0, 1.0, 60, 100, 2), muted],
                    cc: Vec::new(),
                }],
                looped: None,
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        };
        let tm = TempoMap::new(&Time::default(), 48000);
        let mut out = Vec::new();
        clip_midi(&c, &tm, &mut out, &mut Vec::new());
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|e| e.1[1] == 60 && e.1[0] & 15 == 2));
    }

    #[test]
    fn ratchets_expand_and_chance_notes_are_gated() {
        let mut r4 = Note(0.0, 1.0, 60, 100, 0);
        r4.set_ratchet(4);
        let mut maybe = Note(2.0, 1.0, 62, 100, 0);
        maybe.set_chance(30);
        let mut never = Note(3.0, 0.5, 64, 100, 0);
        never.set_chance(0);
        let c = Clip {
            id: 7,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                len: 4.0,
                takes: vec![MidiTake {
                    notes: vec![r4, maybe, never],
                    cc: Vec::new(),
                }],
                looped: None,
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        };
        let tm = TempoMap::new(&Time::default(), 48000);
        let (mut out, mut gated) = (Vec::new(), Vec::new());
        clip_midi(&c, &tm, &mut out, &mut gated);
        let ons = out.iter().filter(|e| e.1[0] & 0xf0 == 0x90).count();
        assert_eq!(ons, 4, "a ratchet of 4 plays 4 note-ons");
        // Each hit is a quarter of the note: ons 6000 samples apart.
        let at: Vec<i64> = out
            .iter()
            .filter(|e| e.1[0] & 0xf0 == 0x90)
            .map(|e| e.0)
            .collect();
        assert_eq!(at, vec![0, 6000, 12000, 18000]);
        // The 30 % note is gated (on and off share the gate); the 0 % note
        // is gone.
        assert_eq!(gated.len(), 2);
        assert_eq!(gated[0].2, gated[1].2);
        assert_eq!(gated[0].2 >> 24, 30);
        // Over many passes it plays about 30 % of the time, always the same
        // way for the same pass.
        let g = gated[0].2;
        let plays = |pass| crate::model::chance_plays((g >> 24) as u8, g & 0xff_ffff, pass);
        let n = (0..1000).filter(|&p| plays(p)).count();
        assert!((230..=370).contains(&n), "{n}");
        assert!((0..50).all(|p| plays(p) == plays(p)));
    }
}

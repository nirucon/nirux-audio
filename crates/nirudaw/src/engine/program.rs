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

pub struct PClip {
    pub start: i64,
    pub frames: u64,
    pub src: u64,
    pub media: Arc<Media>,
    pub gain: f32,
    pub fade_in: u64,
    pub fade_out: u64,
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
            g *= f as f32 / self.fade_in as f32;
        }
        let left = self.frames.saturating_sub(f);
        if self.fade_out > 0 && left < self.fade_out {
            g *= left as f32 / self.fade_out as f32;
        }
        g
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
    pub audio: Vec<PClip>,
    /// Device input channels (left, right; right = left for mono).
    pub input: Option<(usize, usize)>,
    pub armed: bool,
    pub monitor: bool,
    pub trim: f32,
    pub vol: f32,
    pub pan: f32,
    /// A mono source (pan law instead of balance).
    pub mono: bool,
    pub audible: bool,
    pub phase: bool,
    /// (bus buffer, gain, pre fader).
    pub sends: Vec<(usize, f32, bool)>,
    /// Plays into this bus buffer (None: the master).
    pub out: Option<usize>,
    pub lanes: Vec<PLane>,
    /// Delay to line up with the slowest track (plugin latency).
    pub delay: usize,
}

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
    pub master_vol: f32,
    pub master_lanes: Vec<PLane>,
    pub limiter: bool,
    pub ceiling: f32,
    pub looping: Option<(i64, i64)>,
    pub click_on: bool,
    pub click_out: ClickOut,
    pub click_gain: f32,
    /// The count-in plays the project too (`Click::pre_roll`).
    pub pre_roll: bool,
    pub count_in: u32,
    pub parts: Vec<PPart>,
    /// Armed instrument tracks get the MIDI input (their rt indices).
    pub armed_instruments: usize,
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
}

fn lane_points(l: &Lane, tm: &TempoMap) -> Vec<(i64, f32)> {
    l.points
        .iter()
        .map(|&(b, v)| (tm.beat_to_sample(b).round() as i64, v))
        .collect()
}

/// The MIDI of a clip in samples.
fn clip_midi(c: &Clip, tm: &TempoMap, out: &mut Vec<(i64, [u8; 3])>) {
    // A looped clip plays its repeats (written out here, off the audio
    // thread).
    let looped = (c.loop_len().is_some() || !c.comp.is_empty())
        .then(|| c.played_midi())
        .flatten();
    let Some(take) = looped.as_ref().or(c.midi()) else {
        return;
    };
    let len = match &c.data {
        ClipData::Midi { len, .. } => *len,
        _ => return,
    };
    let end = c.start + len;
    let s = |b: f64| tm.beat_to_sample(b).round() as i64;
    for n in &take.notes {
        if n.0 >= len || n.1 <= 0.0 {
            continue;
        }
        let on = c.start + n.0;
        let off = (c.start + n.end()).min(end);
        let ch = n.4 & 15;
        out.push((s(on), [0x90 | ch, n.2 & 127, n.3.clamp(1, 127)]));
        out.push((s(off).max(s(on) + 1), [0x80 | ch, n.2 & 127, 0]));
    }
    for lane in &take.cc {
        for &(b, v) in &lane.points {
            if b > len {
                continue;
            }
            let at = s(c.start + b);
            let msg = match lane.cc {
                CC_PITCHBEND => {
                    let x = ((v.clamp(-1.0, 1.0) * 8192.0) as i32 + 8192).clamp(0, 16383);
                    [0xe0, (x & 127) as u8, (x >> 7) as u8]
                }
                CC_PRESSURE => [0xd0, (v.clamp(0.0, 1.0) * 127.0).round() as u8, 0],
                cc => [0xb0, cc & 127, (v.clamp(0.0, 1.0) * 127.0).round() as u8],
            };
            out.push((at, msg));
        }
    }
}

/// Compile `p` for the engine.
pub fn compile(p: &Project, rate: f32, serial: u64, r: &mut dyn Resolve) -> Program {
    let tm = TempoMap::new(&p.time, rate as u32);
    let solo = p.tracks.iter().any(|t| t.solo);
    // Busses that a soloed track reaches stay audible.
    let mut reached: Vec<u32> = Vec::new();
    if solo {
        let mut stack: Vec<u32> = p.tracks.iter().filter(|t| t.solo).map(|t| t.id).collect();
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
    let bus_of = |id: u32| busses.iter().position(|&b| p.tracks[b].id == id);

    let mut tracks = Vec::with_capacity(order.len());
    let mut lat: Vec<u32> = Vec::new();
    let mut armed_instruments = 0;
    for &i in &order {
        let t = &p.tracks[i];
        let Some(rt) = r.track_rt(t.id) else { continue };
        let mut gens = Vec::new();
        let mut fx = Vec::new();
        let mut latency = 0;
        for s in t.fx.iter().filter(|s| !s.bypass) {
            let Some(idx) = r.slot_rt(s.id) else { continue };
            let gen = crate::plugins::find(&s.plugin).is_some_and(|e| e.note_output);
            if gen && t.kind == TrackKind::Instrument {
                gens.push(idx);
            } else {
                fx.push(idx);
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
        let mut audio = Vec::new();
        for c in t.clips.iter().filter(|c| !c.mute) {
            match &c.data {
                ClipData::Midi { .. } => clip_midi(c, &tm, &mut midi),
                ClipData::Audio {
                    frames,
                    fade_in,
                    fade_out,
                    gain_db,
                    ..
                } => {
                    let ClipData::Audio { takes, .. } = &c.data else {
                        continue;
                    };
                    let start = tm.beat_to_sample(c.start).round() as i64;
                    if !c.comp.is_empty() {
                        // A comp: one engine clip per section, crossfaded.
                        let xf = (crate::comp::XFADE_S * tm.rate).round() as u64;
                        for (off, len, k, fi, fo) in crate::comp::audio_sections(c, xf) {
                            let Some(take) = takes.get(k) else { continue };
                            let Some(media) = r.media(&take.file) else {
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
                            });
                        }
                        continue;
                    }
                    let Some(take) = c.audio() else { continue };
                    let Some(media) = r.media(&take.file) else {
                        continue;
                    };
                    audio.push(PClip {
                        start,
                        frames: *frames,
                        src: take.src,
                        media,
                        gain: db_to_gain(*gain_db),
                        fade_in: *fade_in,
                        fade_out: *fade_out,
                    });
                }
            }
        }
        // Offs before ons at the same sample, so a repeated key restarts.
        midi.sort_by(|a, b| {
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
        let audible =
            !t.mute && (!solo || t.solo || (t.kind == TrackKind::Bus && reached.contains(&t.id)));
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
            audio,
            input,
            armed,
            monitor: match t.monitor {
                Monitor::On => true,
                Monitor::Off => false,
                Monitor::Auto => armed,
            },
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
            lanes,
            delay: 0,
        });
    }
    let most = lat.iter().copied().max().unwrap_or(0);
    for (t, l) in tracks.iter_mut().zip(lat) {
        if t.kind != TrackKind::Bus {
            t.delay = (most - l) as usize;
        }
    }
    let master_fx = p
        .master
        .fx
        .iter()
        .filter(|s| !s.bypass)
        .filter_map(|s| r.slot_rt(s.id))
        .collect();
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
    let buf = || [vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]];
    Program {
        serial,
        rate,
        tracks,
        master_fx,
        master_vol: db_to_gain(p.master.volume_db),
        heat: p.master.heat,
        desk: p.master.desk,
        master_lanes,
        limiter: p.master.limiter,
        ceiling: db_to_gain(p.master.ceiling_db),
        looping,
        click_on: p.click.on,
        click_out: p.click.out,
        click_gain: db_to_gain(p.click.volume_db),
        count_in: p.click.count_in,
        pre_roll: p.click.pre_roll,
        parts,
        armed_instruments,
        end,
        bus_bufs: (0..busses.len()).map(|_| buf()).collect(),
        events: Vec::with_capacity(BLOCK / AUTO_STEP * 64 + 64),
        notes: Vec::with_capacity(2048),
        master: buf(),
        tempo: tm,
        only: None,
    }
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

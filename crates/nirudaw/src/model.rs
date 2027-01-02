//! The project: everything NIRUDAW saves. Time is in beats (quarter
//! notes) everywhere; see `tempo` for bars and samples. Tracks and clips
//! sit behind `Arc` so that keeping old versions for undo costs pointers,
//! not copies (`Arc::make_mut` clones only what an edit touches).
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const FORMAT: &str = "nirudaw-project 1";

/// A note: start (beats from the clip start), length (beats), key,
/// velocity 1..127, and the channel word. Its low 4 bits are the channel
/// 0..15; the rest are flags added in 1.4: `NOTE_MUTED` (kept and drawn but
/// never played or exported), the ratchet (bits 4-6: 1-8 hits inside the
/// note) and the chance (bits 8-14: how many percent of the passes skip
/// it; 0 = always plays). Old projects (a channel byte) load unchanged and
/// a note without flags saves as before.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note(pub f64, pub f64, pub u8, pub u8, #[serde(default)] pub u16);

impl Note {
    pub fn start(&self) -> f64 {
        self.0
    }
    pub fn len(&self) -> f64 {
        self.1
    }
    pub fn end(&self) -> f64 {
        self.0 + self.1
    }
    pub fn key(&self) -> u8 {
        self.2
    }
    pub fn vel(&self) -> u8 {
        self.3
    }
    /// The MIDI channel 0..15 (without the flags).
    pub fn ch(&self) -> u8 {
        (self.4 & 15) as u8
    }
    /// A muted note: drawn faint, not played.
    pub fn muted(&self) -> bool {
        self.4 & NOTE_MUTED != 0
    }
    pub fn set_muted(&mut self, on: bool) {
        if on {
            self.4 |= NOTE_MUTED;
        } else {
            self.4 &= !NOTE_MUTED;
        }
    }
    // 1.16 feel
    /// Pinned: FEEL plays it exactly as written.
    pub fn pinned(&self) -> bool {
        self.4 & NOTE_PIN != 0
    }
    pub fn set_pinned(&mut self, on: bool) {
        if on {
            self.4 |= NOTE_PIN;
        } else {
            self.4 &= !NOTE_PIN;
        }
    }
    /// Set the channel, keeping the flags.
    pub fn set_ch(&mut self, ch: u8) {
        self.4 = (self.4 & !15) | u16::from(ch & 15);
    }
    /// How many hits the note plays inside its length (1 = a plain note).
    pub fn ratchet(&self) -> u8 {
        ((self.4 & NOTE_RATCHET) >> 4) as u8 + 1
    }
    pub fn set_ratchet(&mut self, hits: u8) {
        let r = u16::from(hits.clamp(1, 8) - 1);
        self.4 = (self.4 & !NOTE_RATCHET) | (r << 4);
    }
    /// The chance it plays on a pass, in percent (100 = always).
    pub fn chance(&self) -> u8 {
        100 - (((self.4 & NOTE_SKIP) >> 8) as u8).min(100)
    }
    pub fn set_chance(&mut self, pct: u8) {
        let skip = u16::from(100 - pct.min(100));
        self.4 = (self.4 & !NOTE_SKIP) | (skip << 8);
    }
    /// The hits as played: (start, length) from the clip start. One for a
    /// plain note; a ratchet splits the note into equal steps, each sounding
    /// for 3/4 of its step (at least a little) so the repeats are heard.
    pub fn hits(&self) -> impl Iterator<Item = (f64, f64)> {
        let n = self.ratchet() as usize;
        let step = self.1 / n as f64;
        let len = if n == 1 {
            self.1
        } else {
            (step * 0.75).max(step.min(1e-3))
        };
        let at = self.0;
        (0..n).map(move |i| (at + step * i as f64, len))
    }
}

/// The mute flag in a note's channel word.
pub const NOTE_MUTED: u16 = 0x80;
/// The ratchet bits (hits - 1) in a note's channel word.
pub const NOTE_RATCHET: u16 = 0x70;
/// The chance bits (percent of passes skipped) in a note's channel word.
pub const NOTE_SKIP: u16 = 0x7f00;
// 1.16 feel
/// PIN (FEEL): the note plays exactly as written, FEEL leaves it alone.
pub const NOTE_PIN: u16 = 0x8000;

/// Whether a note with `chance` percent plays on `pass` (a turn of the
/// loop; 0 from each start and in every export). Decided from a hash of
/// `seed` (the clip and the note) and the pass, so a render is the same
/// every time and the loop varies from one turn to the next.
pub fn chance_plays(chance: u8, seed: u32, pass: u32) -> bool {
    if chance >= 100 {
        return true;
    }
    if chance == 0 {
        return false;
    }
    let mut h = seed ^ pass.wrapping_mul(0x9e37_79b9);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h % 100) < u32::from(chance)
}

/// The seed of a note for `chance_plays`: its clip, its place in the clip
/// and its start, mixed.
pub fn chance_seed(clip: u32, index: usize, start: f64) -> u32 {
    let mut h = clip.wrapping_mul(0x85eb_ca6b) ^ (index as u32).wrapping_mul(0xc2b2_ae35);
    h ^= (start.to_bits() >> 20) as u32;
    h
}

/// `chance_seed` after a REROLL (`ClipX::reroll`; 0 leaves it as it was).
pub fn chance_seed_rolled(clip: u32, index: usize, start: f64, reroll: u32) -> u32 {
    let h = chance_seed(clip, index, start);
    if reroll == 0 {
        return h;
    }
    let mut r = reroll.wrapping_mul(0x9e37_79b9) ^ h;
    r ^= r >> 15;
    r = r.wrapping_mul(0x2c1b_3c6d);
    r ^ (r >> 12)
}

/// A controller lane of a MIDI clip: `cc` is 0..127, 128 pitch bend
/// (values -1..1), 129 channel pressure, 130 program change, 131 poly
/// aftertouch of key `key` (1.4.1). Points are (beat from the clip
/// start, value 0..1) in time order; the value holds until the next point
/// (MIDI controllers are steps; lines drawn in the editor become many
/// points).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CcLane {
    pub cc: u8,
    /// Poly aftertouch (`cc` is `CC_POLY`): the key it presses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<u8>,
    pub points: Vec<(f64, f32)>,
}

pub const CC_PITCHBEND: u8 = 128;
pub const CC_PRESSURE: u8 = 129;
/// Program change: values are program / 127 (steps).
pub const CC_PROGRAM: u8 = 130;
/// Poly aftertouch (1.4.1): one lane per key (`CcLane::key`). In a
/// project file the lanes are kept apart in `poly`, so NIRUDAW 1.4.0
/// opens the project (without them).
pub const CC_POLY: u8 = 131;

/// A MIDI take: its notes and controller lanes (poly aftertouch among
/// them, keyed).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(from = "TakeFile")]
pub struct MidiTake {
    pub notes: Vec<Note>,
    pub cc: Vec<CcLane>,
}

/// A MIDI take as it is written: poly aftertouch on its own.
#[derive(Deserialize)]
struct TakeFile {
    notes: Vec<Note>,
    #[serde(default)]
    cc: Vec<CcLane>,
    #[serde(default)]
    poly: Vec<PolyFile>,
}

#[derive(Serialize, Deserialize)]
struct PolyFile {
    key: u8,
    points: Vec<(f64, f32)>,
}

impl From<TakeFile> for MidiTake {
    fn from(f: TakeFile) -> MidiTake {
        let mut cc = f.cc;
        // A plain lane never carries a key; old files have none anyway.
        cc.retain(|l| l.cc != CC_POLY);
        cc.extend(f.poly.into_iter().map(|p| CcLane {
            cc: CC_POLY,
            key: Some(p.key & 127),
            points: p.points,
        }));
        MidiTake { notes: f.notes, cc }
    }
}

impl Serialize for MidiTake {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        struct Plain<'a>(&'a [CcLane]);
        impl Serialize for Plain<'_> {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_seq(self.0.iter().filter(|l| l.key.is_none()))
            }
        }
        struct Poly<'a>(&'a [CcLane]);
        impl Serialize for Poly<'_> {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                #[derive(Serialize)]
                struct P<'b> {
                    key: u8,
                    points: &'b [(f64, f32)],
                }
                s.collect_seq(self.0.iter().filter_map(|l| {
                    l.key.map(|key| P {
                        key,
                        points: &l.points,
                    })
                }))
            }
        }
        let plain = self.cc.iter().any(|l| l.key.is_none());
        let poly = self.cc.iter().any(|l| l.key.is_some());
        let mut st = s.serialize_struct("MidiTake", 1 + plain as usize + poly as usize)?;
        st.serialize_field("notes", &self.notes)?;
        if plain {
            st.serialize_field("cc", &Plain(&self.cc))?;
        } else {
            st.skip_field("cc")?;
        }
        if poly {
            st.serialize_field("poly", &Poly(&self.cc))?;
        } else {
            st.skip_field("poly")?;
        }
        st.end()
    }
}

impl MidiTake {
    pub fn sort(&mut self) {
        self.notes
            .sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
        for l in &mut self.cc {
            l.points.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
    }
    pub fn lane(&self, cc: u8) -> Option<&CcLane> {
        self.cc.iter().find(|l| l.cc == cc && l.key.is_none())
    }
    /// Poly aftertouch of `key`.
    pub fn poly_lane(&self, key: u8) -> Option<&CcLane> {
        self.cc
            .iter()
            .find(|l| l.cc == CC_POLY && l.key == Some(key))
    }
    /// The lane like `l` (the same controller, the same key), made when
    /// there is none: for copying lanes from take to take.
    pub fn lane_like_mut(&mut self, l: &CcLane) -> &mut CcLane {
        if let Some(i) = self.cc.iter().position(|x| x.cc == l.cc && x.key == l.key) {
            &mut self.cc[i]
        } else {
            self.cc.push(CcLane {
                cc: l.cc,
                key: l.key,
                points: Vec::new(),
            });
            self.cc.last_mut().unwrap()
        }
    }
    /// Poly aftertouch of `key`, made when there is none.
    pub fn poly_lane_mut(&mut self, key: u8) -> &mut CcLane {
        self.lane_like_mut(&CcLane {
            cc: CC_POLY,
            key: Some(key & 127),
            points: Vec::new(),
        })
    }
    /// Run `f` with key `key`'s poly aftertouch as the plain `CC_POLY`
    /// lane (`lane(CC_POLY)`), so the editor's lane tools work on it.
    pub fn with_poly<R>(&mut self, key: u8, f: impl FnOnce(&mut MidiTake) -> R) -> R {
        for l in self.cc.iter_mut() {
            if l.cc == CC_POLY && l.key == Some(key) {
                l.key = None;
            }
        }
        let r = f(self);
        for l in self.cc.iter_mut() {
            if l.cc == CC_POLY && l.key.is_none() {
                l.key = Some(key);
            }
        }
        self.cc.retain(|l| l.cc != CC_POLY || !l.points.is_empty());
        r
    }
    pub fn lane_mut(&mut self, cc: u8) -> &mut CcLane {
        if let Some(i) = self.cc.iter().position(|l| l.cc == cc && l.key.is_none()) {
            &mut self.cc[i]
        } else {
            self.cc.push(CcLane {
                cc,
                key: None,
                points: Vec::new(),
            });
            self.cc.last_mut().unwrap()
        }
    }
}

/// An audio source: a file in the project's media folder and the first
/// frame used.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioTake {
    /// Relative to the project folder ("media/rec-001.wav").
    pub file: String,
    /// First frame in the file.
    pub src: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipData {
    Midi {
        /// Length in beats.
        len: f64,
        takes: Vec<MidiTake>,
        /// A looped clip: the length of its source (beats). The notes in
        /// `0..looped` repeat until `len`; later notes are not played.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        looped: Option<f64>,
    },
    Audio {
        /// Length in frames (audio keeps its length in time).
        frames: u64,
        takes: Vec<AudioTake>,
        #[serde(default)]
        fade_in: u64,
        #[serde(default)]
        fade_out: u64,
        #[serde(default)]
        gain_db: f32,
        /// The fades' shape (`model::FADE_CURVES`): 0 linear, 1 smooth
        /// (equal power), 2 fast, 3 slow.
        #[serde(default, skip_serializing_if = "is_zero_u8")]
        fade_curve: u8,
        /// A looped clip: (source length in frames, phase). Clip frame
        /// `f` plays source frame `src + (f + phase) % len`, so the clip
        /// repeats its source without copies (`audioedit::segments`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        looped: Option<(u64, u64)>,
        /// The gain envelope, channel options and crossfade (1.4).
        #[serde(default, skip_serializing_if = "AudioExt::is_plain")]
        ext: AudioExt,
    },
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

fn is_zero_u16(v: &u16) -> bool {
    *v == 0
}

/// How an audio clip's channels play (`AudioExt::stereo`).
pub const STEREO_MODES: [&str; 5] = ["AS RECORDED", "MONO", "LEFT", "RIGHT", "SWAP"];

/// An audio clip's 1.4 extras: all off by default, so a clip without
/// them sounds as before.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioExt {
    /// The gain envelope: (frame of the clip, dB) in time order, on top
    /// of the clip gain, before the track's effects. Joined in dB; before
    /// the first point and after the last the nearest value holds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<(u64, f32)>,
    /// `STEREO_MODES`: 0 as recorded, 1 mono (L+R)/2, 2 left on both,
    /// 3 right on both, 4 left and right swapped.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub stereo: u8,
    /// The polarity flipped.
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip: bool,
    /// The automatic crossfade where this clip starts over an earlier
    /// one: at most this many frames (None: the whole overlap).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xfade: Option<u64>,
    /// The crossfade's shape (`FADE_CURVES`; None: SMOOTH).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xcurve: Option<u8>,
    // 1.10.0 quant
    /// The warped takes of the clip (QUANTIZE AUDIO, warp markers): how
    /// each was made from the take as recorded (`warp::Warp::file` is the
    /// take's file), so a marker moved later renders it again from the
    /// recording.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warps: Vec<crate::warp::Warp>,
    // 1.21 import
    /// Imported from a lossy file: its format ("MP3", "OGG VORBIS"); the
    /// clip shows a small LOSSY badge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lossy: Option<String>,
}

impl AudioExt {
    pub fn is_plain(&self) -> bool {
        *self == AudioExt::default()
    }

    /// The crossfade curve (`FADE_CURVES` index).
    pub fn xcurve(&self) -> u8 {
        self.xcurve.unwrap_or(1)
    }

    /// The envelope in dB at clip frame `f` (0 without points).
    pub fn env_db(&self, f: u64) -> f32 {
        env_at(&self.env, f)
    }
}

/// A gain envelope's dB at frame `f` (points in time order; joined in
/// dB, flat before the first and after the last). Allocation-free.
#[inline]
pub fn env_at(p: &[(u64, f32)], f: u64) -> f32 {
    if p.is_empty() {
        return 0.0;
    }
    if f <= p[0].0 {
        return p[0].1;
    }
    let i = p.partition_point(|q| q.0 <= f);
    if i >= p.len() {
        return p[p.len() - 1].1;
    }
    let (a, b) = (p[i - 1], p[i]);
    let span = (b.0 - a.0) as f32;
    if span <= 0.0 {
        return b.1;
    }
    a.1 + (b.1 - a.1) * ((f - a.0) as f32 / span)
}

/// The envelope moved `d` frames earlier (a left trim of `d`; negative:
/// the clip grew to the left): points before the new start go, the
/// value there is kept as a first point.
pub fn shift_env(env: &mut Vec<(u64, f32)>, d: i64) {
    if env.is_empty() || d == 0 {
        return;
    }
    let at0 = env_at(env, d.max(0) as u64);
    let mut out: Vec<(u64, f32)> = env
        .iter()
        .filter_map(|p| {
            let x = p.0 as i64 - d;
            (x > 0).then_some((x as u64, p.1))
        })
        .collect();
    if d > 0 {
        out.insert(0, (0, at0));
    }
    out.dedup_by(|b, a| a.0 == b.0);
    *env = out;
}

/// The envelope cut at frame `cut`: (left, right), each with the value
/// at the cut so neither half jumps.
/// Gain envelope points: (frame of the clip, dB).
pub type Env = Vec<(u64, f32)>;

pub fn split_env(env: &[(u64, f32)], cut: u64) -> (Env, Env) {
    if env.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let v = env_at(env, cut);
    let mut l: Vec<(u64, f32)> = env.iter().copied().filter(|p| p.0 < cut).collect();
    if l.last().is_none_or(|p| p.0 < cut) {
        l.push((cut, v));
    }
    let mut r: Vec<(u64, f32)> = vec![(0, v)];
    r.extend(env.iter().filter(|p| p.0 > cut).map(|p| (p.0 - cut, p.1)));
    (l, r)
}

/// The envelope of a piece `frames` long played backwards: each point
/// mirrored, so the gain follows the reversed audio.
pub fn mirror_env(env: &mut Vec<(u64, f32)>, frames: u64) {
    if env.is_empty() {
        return;
    }
    let mut out: Vec<(u64, f32)> = env
        .iter()
        .map(|p| (frames.saturating_sub(p.0.min(frames)), p.1))
        .collect();
    out.reverse();
    out.dedup_by(|b, a| a.0 == b.0);
    *env = out;
}

/// A clip's gain envelope (empty for MIDI or none).
pub fn clip_env(c: &Clip) -> &[(u64, f32)] {
    match &c.data {
        ClipData::Audio { ext, .. } => &ext.env,
        _ => &[],
    }
}

/// The fade shapes a clip can have (menu names).
pub const FADE_CURVES: [&str; 4] = ["LINEAR", "SMOOTH", "FAST", "SLOW"];

/// A fade's gain at `t` (0..1 of the fade) for curve `curve`.
#[inline]
pub fn fade_gain(curve: u8, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    match curve {
        // Equal power: a quarter sine.
        1 => (t * std::f32::consts::FRAC_PI_2).sin(),
        // Fast: up quickly, then easing in.
        2 => 1.0 - (1.0 - t) * (1.0 - t),
        // Slow: a long quiet start.
        3 => t * t,
        _ => t,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: u32,
    /// Start in beats.
    pub start: f64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mute: bool,
    /// The take that plays.
    #[serde(default)]
    pub take: usize,
    pub data: ClipData,
    /// Its own colour (a palette index); None: the track's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u8>,
    /// A comp of the takes: (offset from the clip start, take) in time
    /// order, the first at 0; frames for audio, beats for MIDI. Each take
    /// plays from its offset to the next one (crossfaded). Empty: `take`
    /// plays the whole clip.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comp: Vec<(f64, usize)>,
    /// The 1.4.1 take-lane extras (per-take info, comp crossfades); all
    /// empty by default, so a clip without them plays as before.
    #[serde(default, skip_serializing_if = "ClipX::is_plain")]
    pub x: ClipX,
}

/// A clip's 1.4.1 extras (`Clip::x`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClipX {
    /// Per take (by index; missing entries are the default): rating,
    /// colour, clip marks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub info: Vec<TakeInfo>,
    /// How the comp's boundaries crossfade (`comp`): 0 the 1.2-1.4 comp
    /// (a fixed 10 ms in the clip's fade shape), 1 per boundary (`xf`,
    /// default `comp::XF_DEFAULT_MS` equal power).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub v: u8,
    /// The comp boundaries' own crossfades (version 1), by offset.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xf: Vec<Xf>,
    /// REROLL CHANCE: mixed into the seed of its notes with a chance, so
    /// they fall another way (0: the seed of 1.4.0).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub reroll: u32,
    // 1.11.0 proj
    /// Named comps (`comps`): every comp of the clip, the one that plays
    /// (`active`) holding only its name (its sections are `Clip::comp`).
    /// Empty: one comp, COMP 1.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comps: Vec<NamedComp>,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub active: usize,
    // 1.16 feel
    /// FEEL leaves this clip alone (it was baked, or turned off for it).
    #[serde(default, skip_serializing_if = "is_false")]
    pub feel_off: bool,
    /// The clip as it was before BAKE FEEL (RESTORE PRE-FEEL brings it
    /// back) until DISCARD PRE-FEEL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_feel: Option<Box<Clip>>,
    // 1.19 editx
    /// The clip's notes (free text; NOTES panel, CLIP tab).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// LOCK: moves, trims, nudges, splits, deletes, razor and ripple
    /// edits leave the clip alone (`editx::refusal`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub lock: bool,
}

// 1.11.0 proj
/// A comp that waits (`ClipX::comps`): its name, sections, boundary
/// crossfades, the take it plays without sections and its crossfade
/// version (as `Clip::comp`, `ClipX::xf`, `Clip::take`, `ClipX::v`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NamedComp {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comp: Vec<(f64, usize)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xf: Vec<Xf>,
    #[serde(default)]
    pub take: usize,
    #[serde(default)]
    pub v: u8,
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

/// One comp boundary's crossfade (`ClipX::xf`): at comp offset `at`
/// (frames or beats), `ms` long, centred on it, in fade shape `curve`
/// (`FADE_CURVES`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Xf {
    pub at: f64,
    pub ms: f32,
    pub curve: u8,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

impl ClipX {
    pub fn is_plain(&self) -> bool {
        *self == ClipX::default()
    }
}

/// What NIRUDAW knows about one take (`ClipX::info`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TakeInfo {
    /// Star rating 0..=5 (0: not rated).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub stars: u8,
    /// Its own colour (a palette index).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u8>,
    /// Where the input clipped while it was recorded (frames of the take's
    /// file for audio, so they stay put when the take is trimmed or
    /// slipped; `taketools::clip_info` gives clip frames).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<f64>,
    // 1.5.1 tune
    /// TUNING CHECK: where the take sang or played out of tune (frames of
    /// the take's file, like `clips`; `taketools::clip_info` gives clip
    /// frames).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tune: Vec<TuneMark>,
}

// 1.5.1 tune
/// A stretch of a take out of tune (`TakeInfo::tune`): from frame `a` to
/// frame `b`, around MIDI note `note`, `cents` off it (the median; plus
/// is sharp).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TuneMark {
    pub a: f64,
    pub b: f64,
    pub note: i32,
    pub cents: f32,
}

impl Clip {
    pub fn is_midi(&self) -> bool {
        matches!(self.data, ClipData::Midi { .. })
    }
    pub fn takes(&self) -> usize {
        match &self.data {
            ClipData::Midi { takes, .. } => takes.len(),
            ClipData::Audio { takes, .. } => takes.len(),
        }
    }
    pub fn midi(&self) -> Option<&MidiTake> {
        match &self.data {
            ClipData::Midi { takes, .. } => takes.get(self.take).or(takes.first()),
            _ => None,
        }
    }
    pub fn midi_mut(&mut self) -> Option<&mut MidiTake> {
        let t = self.take;
        match &mut self.data {
            ClipData::Midi { takes, .. } => {
                if takes.is_empty() {
                    takes.push(MidiTake::default());
                }
                let i = t.min(takes.len() - 1);
                takes.get_mut(i)
            }
            _ => None,
        }
    }
    /// The source length of a looped MIDI clip (None: not looped, or the
    /// loop is as long as the clip).
    pub fn loop_len(&self) -> Option<f64> {
        match &self.data {
            ClipData::Midi {
                looped: Some(l),
                len,
                ..
            } if *l > 1e-6 && *l < *len - 1e-9 => Some(*l),
            _ => None,
        }
    }

    /// The take that plays with the loop written out (a copy; None for
    /// audio).
    pub fn played_midi(&self) -> Option<MidiTake> {
        let comp = crate::comp::comp_midi(self);
        let t = comp.as_ref().or(self.midi())?;
        Some(match (self.loop_len(), &self.data) {
            (Some(src), ClipData::Midi { len, .. }) => loop_take(t, src, *len),
            _ => t.clone(),
        })
    }

    pub fn audio(&self) -> Option<&AudioTake> {
        match &self.data {
            ClipData::Audio { takes, .. } => takes.get(self.take).or(takes.first()),
            _ => None,
        }
    }
}

/// The notes and controllers of `t` (its source is `0..src` beats)
/// repeated until `len`: every copy is cut where the next one starts.
pub fn loop_take(t: &MidiTake, src: f64, len: f64) -> MidiTake {
    let mut out = MidiTake::default();
    if src <= 1e-6 {
        return t.clone();
    }
    let copies = ((len / src) - 1e-9).ceil().max(1.0) as usize;
    for k in 0..copies {
        let off = k as f64 * src;
        let end = (off + src).min(len);
        for n in t.notes.iter().filter(|n| n.0 < src) {
            let s = n.0 + off;
            if s >= end {
                continue;
            }
            out.notes.push(Note(s, n.1.min(end - s), n.2, n.3, n.4));
        }
        for l in &t.cc {
            let pts: Vec<(f64, f32)> = l
                .points
                .iter()
                .filter(|p| p.0 < src && p.0 + off < end)
                .map(|p| (p.0 + off, p.1))
                .collect();
            if !pts.is_empty() {
                out.lane_like_mut(l).points.extend(pts);
            }
        }
    }
    out.sort();
    out
}

/// Write a looped MIDI clip's repeats out as notes of every take (the
/// clip is then an ordinary clip as long as it was).
pub fn unloop(c: &mut Clip) {
    let Some(src) = c.loop_len() else {
        if let ClipData::Midi { looped, .. } = &mut c.data {
            *looped = None;
        }
        return;
    };
    if let ClipData::Midi { len, takes, looped } = &mut c.data {
        for t in takes.iter_mut() {
            *t = loop_take(t, src, *len);
        }
        *looped = None;
    }
}

/// The name of a new take on a track: "SYNTH T2" (the track's name and
/// the number of the take: one more than the takes already there).
pub fn take_name(track: &str, n: usize) -> String {
    let t = track.trim();
    if t.is_empty() {
        format!("T{n}")
    } else {
        format!("{t} T{n}")
    }
}

/// 1.6.5 tracks: a clip's name after its track `old` is renamed `new`:
/// a name the track gave it ("AUDIO 1" or "AUDIO 1 T3", any case) follows
/// ("GIT AMBIENT L T3"); any other name is the user's (None).
pub fn follow_name(clip: &str, old: &str, new: &str) -> Option<String> {
    let (c, o, n) = (clip.trim(), old.trim(), new.trim());
    if o.is_empty() || n.is_empty() || o == n {
        return None;
    }
    if c.eq_ignore_ascii_case(o) {
        return Some(n.to_string());
    }
    let head = c.get(..o.len())?;
    let rest = c.get(o.len()..)?;
    if !head.eq_ignore_ascii_case(o) {
        return None;
    }
    let num = rest
        .strip_prefix(" T")
        .or_else(|| rest.strip_prefix(" t"))?;
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(take_name(n, num.parse().ok()?))
}

// 1.17 names
/// A clip's name when it lands on the track `to` (a paste, an Alt+drag
/// copy, a move to another track): a name another track gave it
/// ("SAMPLE T1" from the track SAMPLE, any of `others`) becomes `to`'s
/// ("SNARE T1"); a typed name, or one already `to`'s, stays (None).
pub fn adopt_name<'a>(
    clip: &str,
    others: impl IntoIterator<Item = &'a str>,
    to: &str,
) -> Option<String> {
    let to = to.trim();
    if to.is_empty() || follow_name(clip, to, "\u{1}").is_some() {
        return None;
    }
    others
        .into_iter()
        .map(str::trim)
        .filter(|o| !o.is_empty() && !o.eq_ignore_ascii_case(to))
        .filter_map(|o| follow_name(clip, o, to).map(|n| (o.len(), n)))
        .max_by_key(|x| x.0)
        .map(|x| x.1)
}

/// The name of the next take recorded on `t`: one more than the highest
/// "NAME Tn" among its clips.
pub fn next_take_name(t: &Track) -> String {
    let prefix = format!("{} T", t.name.trim()).to_lowercase();
    let n = t
        .clips
        .iter()
        .filter_map(|c| {
            c.name
                .to_lowercase()
                .strip_prefix(&prefix)
                .and_then(|r| r.parse::<usize>().ok())
        })
        .max()
        .unwrap_or(0);
    take_name(&t.name, n + 1)
}

/// A frozen track (rendered to audio to save the processor): the audio
/// track that plays instead, and what to restore when it thaws.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frozen {
    /// The audio track with the render.
    pub audio: u32,
    /// The track was muted before.
    pub mute: bool,
    /// Every slot's bypass before (slot id, bypass).
    pub bypass: Vec<(u32, bool)>,
}

/// A plugin in a track: an instrument or an effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub id: u32,
    /// The plugin's slug ("nirudrone").
    pub plugin: String,
    /// The kit's state text (`niruaudio::plugin::save_state`); empty for
    /// the plugin's defaults.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub bypass: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    Instrument,
    Audio,
    Bus,
    // 1.6.1 route
    /// A VCA fader (1.6.1): a control-only strip with no audio. Its fader,
    /// mute, solo and volume automation act on its members
    /// (`TrackX::vcas`).
    Vca,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Monitor {
    /// On while the track is armed.
    #[default]
    Auto,
    On,
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Send {
    /// The bus track's id.
    pub to: u32,
    pub level_db: f32,
    #[serde(default)]
    pub pre: bool,
}

/// What an automation lane moves.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    /// The fader, in dB.
    Volume,
    /// -1..1.
    Pan,
    /// The level of send `i`, in dB.
    Send(usize),
    /// A plugin parameter: the slot id and the parameter key; the value
    /// is the parameter's plain value.
    Param(u32, String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub target: Target,
    /// (beat, value) in time order, joined by straight lines.
    pub points: Vec<(f64, f32)>,
    /// A lane that is off keeps its points and moves nothing.
    #[serde(default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

impl Lane {
    /// The value at `beat` (None without points).
    pub fn value_at(&self, beat: f64) -> Option<f32> {
        value_at(&self.points, beat)
    }
}

/// Linear interpolation over (beat, value) points; before the first and
/// after the last point the end values hold.
pub fn value_at(points: &[(f64, f32)], beat: f64) -> Option<f32> {
    let first = points.first()?;
    if beat <= first.0 {
        return Some(first.1);
    }
    let i = points.partition_point(|p| p.0 <= beat);
    if i >= points.len() {
        return Some(points[points.len() - 1].1);
    }
    let (a, b) = (points[i - 1], points[i]);
    let span = b.0 - a.0;
    if span <= 0.0 {
        return Some(b.1);
    }
    let t = ((beat - a.0) / span) as f32;
    Some(a.1 + (b.1 - a.1) * t)
}

/// Where a track's audio input comes from: device input channels (one for
/// mono, two for stereo).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Input {
    #[serde(default)]
    pub audio: Vec<u16>,
    // 1.6.5 io
    /// The name the channels had when the track was set to them ("GUITAR
    /// DI"): on another device the track moves to the channels with that
    /// name there (`iomap::follow`). None: just the numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Default for Input {
    fn default() -> Self {
        Input::of(vec![0])
    }
}

impl Input {
    /// Channels without a name.
    pub fn of(audio: Vec<u16>) -> Input {
        Input { audio, name: None }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: u32,
    pub name: String,
    pub kind: TrackKind,
    #[serde(default)]
    pub color: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument: Option<Slot>,
    #[serde(default)]
    pub fx: Vec<Slot>,
    #[serde(default)]
    pub input: Input,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub volume_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub phase: bool,
    #[serde(default)]
    pub sends: Vec<Send>,
    /// A bus to play into instead of the master.
    #[serde(default)]
    pub output: Option<u32>,
    #[serde(default)]
    pub arm: bool,
    #[serde(default)]
    pub monitor: Monitor,
    #[serde(default)]
    pub clips: Vec<Arc<Clip>>,
    #[serde(default)]
    pub automation: Vec<Lane>,
    /// The track header's height in the Record view (logical pixels).
    #[serde(default = "default_height")]
    pub height: u16,
    /// Frozen: its render plays on an audio track, its plugins sleep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<Frozen>,
    /// How the Edit view shows its notes: as notes or as drum hits.
    #[serde(default, skip_serializing_if = "DrumView::is_default")]
    pub drum: DrumView,
    /// The 1.4.1 recording and group extras.
    #[serde(default, skip_serializing_if = "TrackX::is_plain")]
    pub x: TrackX,
}

/// A track's 1.4.1 extras (`Track::x`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackX {
    /// The edit group it belongs to (takes, comps, punches and edits apply
    /// to every track of the group).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<u32>,
    /// `REC_MODES`: 0 TAKES (new takes on lanes, the newest plays),
    /// 1 REPLACE (tape: the new recording replaces, the old stays as a
    /// hidden take).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub rec_mode: u8,
    /// Record safe: it cannot be armed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub rec_safe: bool,
    // 1.5.0 loop
    /// A reamp track (1.5.0): while it records, the DI track's audio
    /// plays out on a device output (and nothing else there), and what
    /// comes back on its input is lined up with the DI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reamp: Option<Reamp>,
    // 1.5.1 di
    /// KEEP DI off (1.5.1): a Live recording does not write this track's
    /// dry input next to its output (`keepdi`). Off only when asked, so
    /// the default (false) keeps the DI.
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_di: bool,
    // 1.6.1 route
    /// Sidechain keys (1.6.1): which track or bus each of this track's
    /// effects listens to on its key input (`KeyIn`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KeyIn>,
    /// The VCA faders this track follows (1.6.1): their levels add to its
    /// fader, their mute mutes it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vcas: Vec<u32>,
    // 1.6.2 folders
    /// The folder this track sits in (1.6.2; `folders`). The tracks of a
    /// folder follow it in the track list, indented under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    /// A folder track (1.6.2): a bus that holds tracks (`parent`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub folder: bool,
    /// A folder shown closed in Record: its tracks are out of sight
    /// there (they still play).
    #[serde(default, skip_serializing_if = "is_false")]
    pub collapsed: bool,
    /// The same in Mix: the folder strip's own toggle hides its tracks'
    /// strips.
    #[serde(default, skip_serializing_if = "is_false")]
    pub mix_closed: bool,
    /// Hidden from view (1.6.2): `HIDE_RECORD`, `HIDE_MIX` (both: 3).
    /// A hidden track still plays.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub hide: u8,
    // 1.7.0 timing
    /// TIME OFFSET (1.7.0): the track's notes and audio clips play this
    /// many milliseconds later (negative: earlier), sample accurate, in
    /// playback and in every render. 0 in projects from before.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub time_offset_ms: f32,
    // 1.7.0 edit
    /// The Edit view's lanes under the notes or hits: their height in
    /// logical pixels (0: the default), as the line over them was
    /// dragged.
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub lanes_h: u16,
    // 1.9.0 edit
    /// Edit lanes sized one by one (their top edge dragged): (lane,
    /// logical pixels) sorted by lane, the velocity lane as 255. The
    /// others share `lanes_h`. Empty in projects from before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lane_hs: Vec<(u8, u16)>,
    // 1.12.0 auto
    /// Record shows the track's automation lanes (saved with the
    /// project, so they open again as they were). False in projects
    /// from before.
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto_open: bool,
    /// Record's automation lane height in logical pixels (0: the
    /// default).
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub auto_h: u16,
    // 1.12.1 bass
    /// The bass sound a NIRUBASS track plays and what it placed
    /// (`bass_sounds::apply_ops`): choosing another takes these away and
    /// never the user's own effects or sends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bass_sound: Option<BassMark>,
    // 1.16 feel
    /// In the FEEL band: its role and amount (None: not in it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel: Option<crate::feel::TrackFeel>,
    // 1.16 drumlayers
    /// The track whose MIDI clips this one plays too (KIT TO TRACKS: a
    /// drum piece track playing the kit's MIDI track; its instrument
    /// answers only its own keys). None in projects from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_from: Option<u32>,
    // 1.16 drums2
    /// KIT OUTPUTS: this audio track plays one output of another track's
    /// instrument (a NIRUDRUMS drum or room output), taken right after
    /// the instrument. None in projects from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aux_from: Option<AuxFrom>,
    /// BAKE: what was baked into this track's audio, so UNBAKE can bring
    /// it back. None when it was never baked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baked: Option<Baked>,
    // 1.19 editx
    /// The track's notes (free text; NOTES panel, TRACK tab).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// LOCK: every clip of the track is locked (`editx::refusal`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub lock: bool,
    /// The colour was chosen by hand (`TrackField::Color`): COLOUR RULES
    /// never change it. False in projects from before.
    #[serde(default, skip_serializing_if = "is_false")]
    pub color_set: bool,
}

// 1.16 drums2
/// A track's source in another track's instrument outputs (`aux_from`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuxFrom {
    /// The track whose instrument has the output.
    pub track: u32,
    /// The output (0: its first extra output, as the plugin lists them).
    pub out: u8,
}

/// What BAKE did to a track (`TrackX::baked`), kept for UNBAKE.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Baked {
    /// The clip ids BAKE added (the rendered audio).
    pub clips: Vec<u32>,
    /// Its KIT OUTPUTS source, taken away while baked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aux_from: Option<AuxFrom>,
    /// Its MIDI source (a ONE MIDI TRACK piece track), taken away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_from: Option<u32>,
    /// Its own clips that BAKE muted (MIDI clips of a piece track).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted: Vec<u32>,
    /// Its instrument's bypass before BAKE (it is bypassed while baked).
    #[serde(default)]
    pub bypass: bool,
    /// Whether the insert effects were baked too (post FX): then they are
    /// bypassed while baked; the slot ids and their bypass before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fx: Vec<(u32, bool)>,
    /// Whether FEEL was baked in (its timing and dynamics).
    #[serde(default)]
    pub feel: bool,
    /// A piece track (an instrument) is baked to a new audio track: this
    /// audio track's source track, kept muted and hidden, and its mute
    /// and hide before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<u32>,
    #[serde(default)]
    pub source_mute: bool,
    #[serde(default)]
    pub source_hide: u8,
}

// 1.12.1 bass
/// A bass sound on a track: its name, the insert slots it placed (NIRURIG
/// and the effects after it) and the returns it sends to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BassMark {
    pub name: String,
    #[serde(default)]
    pub slots: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<u32>,
}

impl TrackX {
    /// The height lane `cc` was sized to on its own (0: shared).
    pub fn lane_h(&self, cc: u8) -> u16 {
        self.lane_hs
            .iter()
            .find(|l| l.0 == cc)
            .map(|l| l.1)
            .unwrap_or(0)
    }

    /// Size lane `cc` on its own (0: back to the shared height).
    pub fn set_lane_h(&mut self, cc: u8, h: u16) {
        self.lane_hs.retain(|l| l.0 != cc);
        if h > 0 {
            self.lane_hs.push((cc, h.min(2000)));
            self.lane_hs.sort_unstable();
        }
    }
}

// 1.7.0 timing
fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

/// The TIME OFFSET's range (ms) and its finest step.
pub const TIME_OFFSET_MAX_MS: f32 = 100.0;
pub const TIME_OFFSET_STEP_MS: f32 = 0.1;

/// A TIME OFFSET as it is kept: within the range, on 0.1 ms steps.
pub fn clamp_time_offset(ms: f32) -> f32 {
    if !ms.is_finite() {
        return 0.0;
    }
    let v = (ms.clamp(-TIME_OFFSET_MAX_MS, TIME_OFFSET_MAX_MS) * 10.0).round() / 10.0;
    if v == 0.0 {
        0.0
    } else {
        v
    }
}

/// A TIME OFFSET in samples at `rate` (positive: later).
pub fn time_offset_samples(ms: f32, rate: f32) -> i64 {
    (clamp_time_offset(ms) as f64 * rate as f64 / 1000.0).round() as i64
}

// 1.6.2 folders
/// `TrackX::hide`: not in the Record view.
pub const HIDE_RECORD: u8 = 1;
/// `TrackX::hide`: not in the Mix view.
pub const HIDE_MIX: u8 = 2;

// 1.6.1 route
/// A sidechain key: effect `slot` (on the track that holds this) hears
/// track or bus `from` on its key input. The key is `from`'s sound after
/// its effects and before its fader, so the fader, mute and solo of the
/// key track do not change how the effect reacts (a muted "ghost" kick
/// still keys), lined up with the plugin delay compensation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyIn {
    pub slot: u32,
    pub from: u32,
}

// 1.5.0 loop
/// Where a reamp track's DI comes from and goes out (`TrackX::reamp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reamp {
    /// The DI track (its clips as they play, before its effects).
    pub source: u32,
    /// The device output channel (0-based) the DI goes out on.
    pub out: u16,
}

/// `TrackX::rec_mode` names.
pub const REC_MODES: [&str; 2] = ["TAKES", "REPLACE"];

impl TrackX {
    pub fn is_plain(&self) -> bool {
        *self == TrackX::default()
    }
}

/// NOTES (a piano roll) or HITS (a drum grid) in the Edit view; AUTO is
/// HITS for the drum machines and for NIRUSAMPLE in Slice mode or with
/// the Drum trigger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitsMode {
    #[default]
    Auto,
    Notes,
    Hits,
}

/// A track's drum grid settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DrumView {
    #[serde(default)]
    pub mode: HitsMode,
    /// Only the rows that have hits.
    #[serde(default)]
    pub only_used: bool,
    /// Every row, also when the clip has hits (with neither, a clip with
    /// hits shows only its rows: USED ROWS by default).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all_rows: bool,
    /// Row names the user gave (MIDI key: name).
    #[serde(
        default,
        skip_serializing_if = "std::collections::BTreeMap::is_empty",
        deserialize_with = "key_names"
    )]
    pub names: std::collections::BTreeMap<u8, String>,
    // 1.16 drummer
    /// DRUMMER: the drum each key played when DRUMMER last wrote or
    /// fitted the track (key: `drummer::Slot` text, "snare.0.hit"), so a
    /// groove follows its drums to another kit (FIT TO KIT). Empty in
    /// projects from before (General MIDI is assumed then).
    #[serde(
        default,
        skip_serializing_if = "std::collections::BTreeMap::is_empty",
        deserialize_with = "key_names"
    )]
    pub roles: std::collections::BTreeMap<u8, String>,
    /// DRUMMER's rules turned off (`drummer::RULE_*` bits): a crash closes
    /// an open hi-hat, an accent after a fill.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub rules_off: u8,
    /// DRUMMER: LIMB CHECK turned off for this track (`Shift+B`). On for
    /// new tracks and in projects from before (the field is missing).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub limb_off: bool,
}

/// Row names by key: JSON writes the keys as strings ("36"), which serde
/// reads back as numbers in a plain struct but not inside the IPC's
/// tagged messages (1.7.0 fix: naming a row over IPC failed to parse).
fn key_names<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<std::collections::BTreeMap<u8, String>, D::Error> {
    let m: std::collections::BTreeMap<String, String> = Deserialize::deserialize(d)?;
    Ok(m.into_iter()
        .filter_map(|(k, v)| k.trim().parse::<u8>().ok().map(|k| (k, v)))
        .collect())
}

impl DrumView {
    pub fn is_default(&self) -> bool {
        *self == DrumView::default()
    }
}

/// The drum machines among the instruments (their notes are hits).
pub const DRUM_PLUGINS: &[&str] = &["nirupulse", "nirudrums", "nirubeat"];

/// A `[params]` value of a plugin state text (`key = "Text"` or a number),
/// without the quotes.
pub fn state_param<'a>(state: &'a str, key: &str) -> Option<&'a str> {
    let mut in_params = false;
    for l in state.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            in_params = l == "[params]";
            continue;
        }
        if !in_params {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            if k.trim() == key {
                return Some(v.trim().trim_matches('"'));
            }
        }
    }
    None
}

fn default_height() -> u16 {
    64
}

impl Track {
    pub fn new(id: u32, name: &str, kind: TrackKind) -> Track {
        Track {
            id,
            name: name.to_string(),
            kind,
            color: (id % 8) as u8,
            instrument: None,
            fx: Vec::new(),
            input: Input::default(),
            gain_db: 0.0,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            phase: false,
            sends: Vec::new(),
            output: None,
            arm: false,
            monitor: Monitor::Auto,
            clips: Vec::new(),
            automation: Vec::new(),
            height: default_height(),
            frozen: None,
            drum: DrumView::default(),
            x: TrackX::default(),
        }
    }

    /// Whether the Edit view shows this track's notes as drum hits.
    pub fn hits(&self) -> bool {
        match self.drum.mode {
            HitsMode::Hits => true,
            HitsMode::Notes => false,
            HitsMode::Auto => self.auto_hits(),
        }
    }

    /// AUTO: the drum machines, and NIRUSAMPLE slicing or playing drums.
    pub fn auto_hits(&self) -> bool {
        let Some(s) = self.instrument.as_ref() else {
            return false;
        };
        if DRUM_PLUGINS.contains(&s.plugin.as_str()) {
            return true;
        }
        s.plugin == "nirusample"
            && (state_param(&s.state, "mode") == Some("Slice")
                || state_param(&s.state, "trigger") == Some("Drum"))
    }

    /// Every slot of the track: the instrument first, then the effects.
    pub fn slots(&self) -> impl Iterator<Item = &Slot> {
        self.instrument.iter().chain(self.fx.iter())
    }

    pub fn slots_mut(&mut self) -> impl Iterator<Item = &mut Slot> {
        self.instrument.iter_mut().chain(self.fx.iter_mut())
    }

    pub fn lane(&self, t: &Target) -> Option<&Lane> {
        self.automation.iter().find(|l| &l.target == t)
    }

    pub fn clip(&self, id: u32) -> Option<&Arc<Clip>> {
        self.clips.iter().find(|c| c.id == id)
    }

    /// Stereo input (two channels).
    pub fn stereo(&self) -> bool {
        self.input.audio.len() >= 2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimeMode {
    /// Bars and beats, tempo and meter.
    Bars,
    /// Minutes and seconds; one beat is one second, no grid.
    Free,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoPoint {
    pub beat: f64,
    pub bpm: f64,
    /// The tempo glides (linearly in beats) from here to the next
    /// point's tempo instead of jumping there.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ramp: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeterPoint {
    /// Where the meter starts (beats, on a bar line).
    pub beat: f64,
    pub num: u32,
    pub den: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Time {
    pub mode: TimeMode,
    pub tempo: Vec<TempoPoint>,
    pub meter: Vec<MeterPoint>,
}

impl Default for Time {
    fn default() -> Self {
        Time {
            mode: TimeMode::Bars,
            tempo: vec![TempoPoint {
                beat: 0.0,
                bpm: 120.0,
                ramp: false,
            }],
            meter: vec![MeterPoint {
                beat: 0.0,
                num: 4,
                den: 4,
            }],
        }
    }
}

/// How Live leaves a part when it is told to go on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    /// At the next bar line.
    #[default]
    Bar,
    /// At the end of the part.
    End,
    /// At once (with the part's crossfade).
    Now,
}

/// A song part (a region): Live plays the parts in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub id: u32,
    pub name: String,
    pub start: f64,
    pub end: f64,
    /// Loop the part until told to go on.
    #[serde(default)]
    pub hold: bool,
    #[serde(default)]
    pub change: Change,
    /// Crossfade at a change, milliseconds (0: a cut on the beat).
    #[serde(default)]
    pub fade_ms: u32,
    #[serde(default)]
    pub color: u8,
}

/// A song of a tape-reel session (docs/NIRUDAW.md, "Songs"): a region of
/// the project with its own name, key and (through the tempo map at its
/// start) tempo and meter. Every song shares the tracks, plugins and
/// mixer; EXPORT ALBUM writes one file per song, Live jumps between them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub id: u32,
    pub name: String,
    pub start: f64,
    pub end: f64,
    /// The key as text ("D minor"; empty: none given).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(default)]
    pub color: u8,
}

/// Part morphing: how a part is reached (a glide over some bars) and
/// the mixer and plugin values it plays with (a snapshot).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PartScene {
    /// The part (id).
    pub part: u32,
    /// Bars the glide into this part takes (0: at once).
    #[serde(default)]
    pub morph_bars: u32,
    /// The values; None: the faders as they stand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snap: Option<Snapshot>,
}

/// A mixer and its plugins' continuous parameters at one moment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub tracks: Vec<SnapTrack>,
    /// (slot id, parameter key, plain value).
    #[serde(default)]
    pub params: Vec<(u32, String, f32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SnapTrack {
    pub id: u32,
    pub volume_db: f32,
    pub pan: f32,
    /// Send levels (dB), in the track's send order.
    #[serde(default)]
    pub sends: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: u32,
    pub name: String,
    pub beat: f64,
    /// A palette index; None: the accent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u8>,
}

/// A line of the LYRICS & CHORDS lane: a lyric line or a chord, at a beat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LyricKind {
    #[default]
    Lyric,
    Chord,
}

impl LyricKind {
    /// Chords sort before the words on the same beat.
    pub fn cmp_key(self) -> u8 {
        match self {
            LyricKind::Chord => 0,
            LyricKind::Lyric => 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LyricItem {
    pub id: u32,
    pub beat: f64,
    #[serde(default)]
    pub kind: LyricKind,
    pub text: String,
    // 1.5.2 lyrics
    /// LYRICS SYNC: where each word of the line starts, in beats from
    /// the line (none: not synced).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub on: bool,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClickOut {
    #[default]
    Main,
    Cue,
    Both,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Click {
    pub on: bool,
    /// Bars of count-in before recording (0: none).
    pub count_in: u32,
    pub out: ClickOut,
    pub volume_db: f32,
    /// Loop recording makes a take per pass (else the last pass replaces).
    #[serde(default)]
    pub loop_takes: bool,
    /// Recording MIDI over a MIDI clip (`overdub`): 0 a new clip or take,
    /// 1 merge into it (loop passes build up), 2 replace what it had in
    /// the time played over.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub midi_over: u8,
    /// Pre-roll: the count-in bars play the project too (not only the
    /// click), so you hear where the recording comes in.
    #[serde(default)]
    pub pre_roll: bool,
    /// Voice cues: the click says the next part's name a bar before it
    /// and counts the count-in. Only where the click goes.
    #[serde(default = "yes")]
    pub voice: bool,
    /// The voice's level against the click, dB.
    #[serde(default)]
    pub voice_db: f32,
    /// Record quantize (1.4): recorded MIDI lands on this grid (beats;
    /// 0: as played).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub rec_quantize: f64,
    /// Auto punch (1.4.1): bars played before the punch range (recording
    /// already) and after it, then the transport stops.
    #[serde(default = "two_u8")]
    pub punch_pre: u8,
    #[serde(default = "one_u8")]
    pub punch_post: u8,
    /// The crossfade where a punch comes in and goes out (ms).
    #[serde(default = "xf_ms")]
    pub punch_xf: f32,
    /// Punch boundaries move (up to 80 ms) to a quiet place or to just
    /// before the next attack.
    #[serde(default = "yes")]
    pub smart: bool,
    // 1.5.0 recmode
    /// The record mode (`crate::recmode::RecMode`): 0 FROM CURSOR, 1
    /// PUNCH RANGE, 2 PUNCH CLIP. None (projects before 1.5): PUNCH RANGE
    /// when the punch range is on, else FROM CURSOR, as 1.4 recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_mode: Option<u8>,
    /// AUTO REVIEW: after a punch the transport plays it once from the
    /// pre-roll (off by default).
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto_review: bool,
    // 1.6.4 click
    /// The click's sound (BEEP, the sound before 1.6.4, by default).
    #[serde(default, skip_serializing_if = "ClickSound::is_beep")]
    pub sound: ClickSound,
    /// How much louder the first count of a bar is than the others (dB,
    /// 0 or more). The default is the level step the click always had.
    #[serde(default = "accent_db", skip_serializing_if = "is_accent_default")]
    pub accent_db: f32,
    /// Subdivision clicks between the counts, quieter: 0 off, 8 every
    /// eighth note, 16 every sixteenth.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub sub: u8,
    // 1.20 free time
    /// FREE TIME recording (off by default): no click and no count-in;
    /// after a take on the guide track NIRUDAW offers the tempo map from
    /// it (TEMPO FROM PLAYING), KEEP turns this off again.
    #[serde(default, skip_serializing_if = "is_false")]
    pub free_time: bool,
    /// The track whose playing sets the tempo (None: the first audio
    /// track recorded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_guide: Option<u32>,
}

impl Click {
    // 1.20 free time
    /// The click sounds (on, and not in FREE TIME recording).
    pub fn sounds(&self) -> bool {
        self.on && !self.free_time
    }
}

/// The click's level range in the CLICK menu and Settings (dB).
pub const CLICK_DB_MIN: f32 = -40.0;
pub const CLICK_DB_MAX: f32 = 6.0;
/// The click's default level (dB).
pub const CLICK_DB_DEFAULT: f32 = -12.0;
/// The accent the click always had: the first count at full level, the
/// others at 0.6 (about 4.4 dB).
pub const CLICK_ACCENT_DB: f32 = 4.436_975;
/// The accent's range (dB).
pub const CLICK_ACCENT_MAX: f32 = 12.0;

fn accent_db() -> f32 {
    CLICK_ACCENT_DB
}

fn is_accent_default(v: &f32) -> bool {
    *v == CLICK_ACCENT_DB
}

/// The click's synthesized sounds (1.6.4). Each has an accent variant,
/// higher or brighter, for the first count of a bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClickSound {
    /// A short sine burst (the click before 1.6.4).
    #[default]
    Beep,
    /// A woodblock.
    Wood,
    /// A stick on a rim.
    Stick,
    /// A clave.
    Clave,
    /// A short closed hi-hat (noise).
    Hat,
    /// A low, gentle tick for quiet takes.
    Soft,
}

impl ClickSound {
    pub const ALL: [ClickSound; 6] = [
        ClickSound::Beep,
        ClickSound::Wood,
        ClickSound::Stick,
        ClickSound::Clave,
        ClickSound::Hat,
        ClickSound::Soft,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ClickSound::Beep => "BEEP",
            ClickSound::Wood => "WOOD",
            ClickSound::Stick => "STICK",
            ClickSound::Clave => "CLAVE",
            ClickSound::Hat => "HAT",
            ClickSound::Soft => "SOFT",
        }
    }

    pub fn is_beep(&self) -> bool {
        *self == ClickSound::Beep
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

/// The subdivision steps of the click: off, eighths, sixteenths.
pub const CLICK_SUBS: [u8; 3] = [0, 8, 16];

/// The subdivision's name ("OFF", "1/8", "1/16").
pub fn click_sub_name(sub: u8) -> &'static str {
    match sub {
        8 => "1/8",
        16 => "1/16",
        _ => "OFF",
    }
}

fn two_u8() -> u8 {
    2
}
fn one_u8() -> u8 {
    1
}
fn xf_ms() -> f32 {
    20.0
}

fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

impl Default for Click {
    fn default() -> Self {
        Click {
            on: false,
            count_in: 1,
            out: ClickOut::Main,
            volume_db: CLICK_DB_DEFAULT,
            loop_takes: true,
            midi_over: 0,
            pre_roll: false,
            voice: true,
            voice_db: 0.0,
            rec_quantize: 0.0,
            punch_pre: 2,
            punch_post: 1,
            punch_xf: 20.0,
            smart: true,
            record_mode: None,
            auto_review: false,
            sound: ClickSound::Beep,
            accent_db: CLICK_ACCENT_DB,
            sub: 0,
            free_time: false,
            free_guide: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Master {
    #[serde(default)]
    pub fx: Vec<Slot>,
    #[serde(default)]
    pub volume_db: f32,
    #[serde(default = "yes")]
    pub limiter: bool,
    #[serde(default = "default_ceiling")]
    pub ceiling_db: f32,
    #[serde(default)]
    pub automation: Vec<Lane>,
    /// The CONSOLE's desk model for new strips (NIRUSTRIP `model` index).
    #[serde(default)]
    pub desk: u8,
    /// HEAT: the whole desk driven harder (0: off, exactly as before).
    #[serde(default)]
    pub heat: Heat,
    // 1.8.0 master
    /// The master presets on now: a target and stacked characters with
    /// their AMOUNT (`masters`; old projects: none).
    #[serde(default, skip_serializing_if = "crate::masters::MasterLook::is_empty")]
    pub look: crate::masters::MasterLook,
}

/// HEAT, the master section's big knob: every track's preamp and
/// transformer (NIRUSTRIP's colour stage of the desk model) and the
/// summing bus driven together.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heat {
    /// 0..1; 0 is off (no processing at all).
    #[serde(default)]
    pub amount: f32,
    /// -1 warm .. +1 bright.
    #[serde(default)]
    pub tone: f32,
    /// 0..1: how far each channel's parts are from the others.
    #[serde(default = "default_drift")]
    pub drift: f32,
    /// The desk's hiss, heard only while a channel has signal.
    #[serde(default)]
    pub noise: bool,
    /// A trace of the neighbouring channels (-60 dB, more with HEAT).
    #[serde(default)]
    pub crosstalk: bool,
}

fn default_drift() -> f32 {
    0.3
}

impl Default for Heat {
    fn default() -> Self {
        Heat {
            amount: 0.0,
            tone: 0.0,
            drift: default_drift(),
            noise: false,
            crosstalk: false,
        }
    }
}

impl Heat {
    pub fn on(&self) -> bool {
        self.amount > 0.0005
    }
}

fn default_ceiling() -> f32 {
    -1.0
}

impl Default for Master {
    fn default() -> Self {
        Master {
            fx: Vec::new(),
            volume_db: 0.0,
            limiter: true,
            ceiling_db: -1.0,
            automation: Vec::new(),
            desk: 0,
            heat: Heat::default(),
            look: Default::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub format: String,
    pub name: String,
    pub sample_rate: u32,
    pub time: Time,
    #[serde(default)]
    pub tracks: Vec<Arc<Track>>,
    #[serde(default)]
    pub master: Master,
    #[serde(default)]
    pub parts: Vec<Part>,
    /// The songs of a tape-reel session (none: the project is one song).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub songs: Vec<Song>,
    /// Part morphing (by part id): snapshots and glide lengths.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenes: Vec<PartScene>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default, rename = "loop")]
    pub looping: Range,
    #[serde(default)]
    pub punch: Range,
    #[serde(default)]
    pub click: Click,
    /// The highest id handed out (tracks, clips, slots, parts, markers).
    #[serde(default)]
    pub next_id: u32,
    /// Notes for the project (free text).
    #[serde(default)]
    pub notes: String,
    /// The LYRICS & CHORDS lane, sorted by beat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lyrics: Vec<LyricItem>,
    /// Automatic crossfades where audio clips overlap on a track (1.4;
    /// new projects have them on, older ones keep their sound until it is
    /// turned on).
    #[serde(default, skip_serializing_if = "is_false")]
    pub xfades: bool,
    /// A clip placed wholly inside another plays on top of it, crossfaded
    /// at both edges (1.4.1; older projects sum the two as before).
    #[serde(default, skip_serializing_if = "is_false")]
    pub on_top: bool,
    /// Linked parts (1.5.0, `links`): (part id, link set). Parts of a set
    /// share their music; an edit in one is made in all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<(u32, u32)>,
    // 1.6.1 outs
    /// Cue (headphone) mixes, CUE 1 first (`cues`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<crate::cues::Cue>,
    // 1.6.1 mod
    /// Modulators (LFO, DRIFT, FOLLOWER, STEPS) and what they move.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<crate::modulate::Modulator>,
    // 1.6.2 sizes
    /// Saved looks of the Record view (F5 to F8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<crate::views::SavedView>,
    // 1.10.0 denoise
    /// The noise learned with LEARN NOISE FROM SELECTION, for DENOISE on
    /// any clip of the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<Box<crate::denoise::Profile>>,
    // 1.16 feel
    /// FEEL, the band's performance feel (None: never used; off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel: Option<Box<crate::feel::Feel>>,
    // 1.17 mix
    /// Named mix versions (A, B, C) and the mix hints dismissed
    /// (`mixversions`; None: never used).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mixing: Option<Box<crate::mixversions::Mixing>>,
    // 1.19 mix
    /// Each insert's MIX knob below 100 % (slot id -> wet share 0..1);
    /// a slot not here is at 100 %. Empty in projects from before.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub fx_mix: std::collections::BTreeMap<u32, f32>,
    // 1.19 export
    /// The release info (album, songs' titles, ISRCs, cover) and the
    /// export queue (`release`; None: never used).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<Box<crate::release::Release>>,
    // 1.20 refs
    /// The reference songs of Mix A/B (at most `refs::SLOTS`), each
    /// with its own loop region. Only heard, never exported.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<crate::refs::RefSlot>,
}

impl Project {
    // 1.19 mix
    /// Slot `id`'s MIX (1.0: 100 %, the plugin alone).
    pub fn fx_mix_of(&self, id: u32) -> f32 {
        self.fx_mix
            .get(&id)
            .copied()
            .filter(|m| m.is_finite())
            .map(|m| m.clamp(0.0, 1.0))
            .unwrap_or(1.0)
    }

    /// Part `part`'s morphing, if it has any.
    pub fn scene(&self, part: u32) -> Option<&PartScene> {
        self.scenes.iter().find(|s| s.part == part)
    }

    pub fn new(name: &str) -> Project {
        Project {
            format: FORMAT.to_string(),
            name: name.to_string(),
            sample_rate: 48000,
            time: Time::default(),
            tracks: Vec::new(),
            master: Master::default(),
            parts: Vec::new(),
            songs: Vec::new(),
            scenes: Vec::new(),
            markers: Vec::new(),
            looping: Range {
                on: false,
                start: 0.0,
                end: 16.0,
            },
            punch: Range::default(),
            click: Click::default(),
            next_id: 0,
            notes: String::new(),
            lyrics: Vec::new(),
            xfades: true,
            on_top: true,
            links: Vec::new(),
            cues: Vec::new(),
            mods: Vec::new(),
            views: Vec::new(),
            noise: None,
            feel: None,
            mixing: None,
            fx_mix: std::collections::BTreeMap::new(),
            release: None,
            references: Vec::new(),
        }
    }

    pub fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    pub fn track(&self, id: u32) -> Option<&Arc<Track>> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_index(&self, id: u32) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: u32) -> Option<&mut Track> {
        self.tracks
            .iter_mut()
            .find(|t| t.id == id)
            .map(Arc::make_mut)
    }

    /// The track and clip with this clip id.
    pub fn find_clip(&self, clip: u32) -> Option<(&Arc<Track>, &Arc<Clip>)> {
        self.tracks
            .iter()
            .find_map(|t| t.clip(clip).map(|c| (t, c)))
    }

    // 1.6.1 route
    /// The track or bus effect `slot` is keyed from (its sidechain).
    pub fn key_of(&self, slot: u32) -> Option<u32> {
        self.slot_track(slot)?
            .x
            .keys
            .iter()
            .find(|k| k.slot == slot)
            .map(|k| k.from)
    }

    /// The tracks that follow VCA `id`.
    pub fn vca_members(&self, id: u32) -> impl Iterator<Item = &Arc<Track>> {
        self.tracks.iter().filter(move |t| t.x.vcas.contains(&id))
    }

    /// The track that holds slot `id` (None: the master or nowhere).
    pub fn slot_track(&self, id: u32) -> Option<&Arc<Track>> {
        self.tracks.iter().find(|t| t.slots().any(|s| s.id == id))
    }

    pub fn slot(&self, id: u32) -> Option<&Slot> {
        self.tracks
            .iter()
            .flat_map(|t| t.slots())
            .chain(self.master.fx.iter())
            .find(|s| s.id == id)
    }

    pub fn slot_mut(&mut self, id: u32) -> Option<&mut Slot> {
        if let Some(i) = self.master.fx.iter().position(|s| s.id == id) {
            return self.master.fx.get_mut(i);
        }
        let t = self
            .tracks
            .iter()
            .position(|t| t.slots().any(|s| s.id == id))?;
        Arc::make_mut(&mut self.tracks[t])
            .slots_mut()
            .find(|s| s.id == id)
    }

    /// Every slot in the project with its track id (0 for the master).
    pub fn all_slots(&self) -> Vec<(u32, &Slot)> {
        let mut v: Vec<(u32, &Slot)> = Vec::new();
        for t in &self.tracks {
            for s in t.slots() {
                v.push((t.id, s));
            }
        }
        for s in &self.master.fx {
            v.push((0, s));
        }
        v
    }

    pub fn free_time(&self) -> bool {
        self.time.mode == TimeMode::Free
    }

    /// The last beat anything happens (clips, parts, markers).
    pub fn end_beat(&self, tm: &crate::tempo::TempoMap) -> f64 {
        let mut end: f64 = 0.0;
        for t in &self.tracks {
            for c in &t.clips {
                end = end.max(clip_end(c, tm));
            }
        }
        for p in &self.parts {
            end = end.max(p.end);
        }
        for s in &self.songs {
            end = end.max(s.end);
        }
        end
    }

    /// The song (index) at `beat`.
    pub fn song_at(&self, beat: f64) -> Option<usize> {
        self.songs
            .iter()
            .position(|s| beat >= s.start - 1e-9 && beat < s.end - 1e-9)
    }

    /// Make every id unique and `next_id` above them all (after a load).
    pub fn repair_ids(&mut self) {
        let mut max = self.next_id;
        for t in &self.tracks {
            max = max.max(t.id);
            for c in &t.clips {
                max = max.max(c.id);
            }
            for s in t.slots() {
                max = max.max(s.id);
            }
        }
        for s in &self.master.fx {
            max = max.max(s.id);
        }
        for p in &self.parts {
            max = max.max(p.id);
        }
        for s in &self.songs {
            max = max.max(s.id);
        }
        for m in &self.markers {
            max = max.max(m.id);
        }
        self.next_id = max;
    }
}

/// The beat a clip ends at.
pub fn clip_end(c: &Clip, tm: &crate::tempo::TempoMap) -> f64 {
    match &c.data {
        ClipData::Midi { len, .. } => c.start + len,
        ClipData::Audio { frames, .. } => {
            let s = tm.beat_to_sample(c.start);
            tm.sample_to_beat(s + *frames as f64)
        }
    }
}

/// Decibels to gain (-inf below -144).
pub fn db_to_gain(db: f32) -> f32 {
    if db <= -144.0 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

pub fn gain_to_db(g: f32) -> f32 {
    if g <= 1e-8 {
        -144.0
    } else {
        20.0 * g.log10()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolation_holds_the_ends() {
        let p = vec![(0.0, 0.0), (4.0, 1.0)];
        assert_eq!(value_at(&p, -1.0), Some(0.0));
        assert_eq!(value_at(&p, 2.0), Some(0.5));
        assert_eq!(value_at(&p, 9.0), Some(1.0));
        assert_eq!(value_at(&[], 1.0), None);
    }

    #[test]
    fn a_looped_clip_repeats_its_source_and_cuts_the_last_copy() {
        let t = MidiTake {
            notes: vec![Note(0.0, 1.0, 60, 100, 0), Note(1.5, 1.0, 64, 90, 0)],
            cc: vec![CcLane {
                cc: 1,
                key: None,
                points: vec![(0.0, 0.2), (1.0, 0.8)],
            }],
        };
        // Two beats repeated over five: copies at 0, 2 and 4 (cut at 5).
        let l = loop_take(&t, 2.0, 5.0);
        let starts: Vec<f64> = l.notes.iter().map(|n| n.0).collect();
        assert_eq!(starts, vec![0.0, 1.5, 2.0, 3.5, 4.0]);
        // The note at 1.5 is cut where the next copy starts.
        assert_eq!(l.notes[1].1, 0.5);
        assert_eq!(l.notes[4].1, 1.0);
        // CC points: 0 and 1 in each copy, but 5 is past the end.
        assert_eq!(l.lane(1).unwrap().points.len(), 5);
        let mut c = Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 1,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                len: 5.0,
                takes: vec![t],
                looped: Some(2.0),
            },
        };
        assert_eq!(c.loop_len(), Some(2.0));
        assert_eq!(c.played_midi().unwrap().notes.len(), 5);
        unloop(&mut c);
        assert_eq!(c.loop_len(), None);
        assert_eq!(c.midi().unwrap().notes.len(), 5);
    }

    #[test]
    fn takes_are_named_after_the_track() {
        assert_eq!(take_name("SYNTH", 2), "SYNTH T2");
        // 1.6.5 tracks: names the track gave follow a rename.
        assert_eq!(
            follow_name("AUDIO 1 T1", "AUDIO 1", "GIT AMBIENT L").as_deref(),
            Some("GIT AMBIENT L T1")
        );
        assert_eq!(
            follow_name("audio 1 t12", "AUDIO 1", "GIT").as_deref(),
            Some("GIT T12")
        );
        assert_eq!(
            follow_name("AUDIO 1", "AUDIO 1", "GIT").as_deref(),
            Some("GIT")
        );
        assert_eq!(follow_name("AUDIO 1 T1 riff", "AUDIO 1", "GIT"), None);
        assert_eq!(follow_name("Verse riff", "AUDIO 1", "GIT"), None);
        assert_eq!(follow_name("AUDIO 12 T1", "AUDIO 1", "GIT"), None);
        assert_eq!(follow_name("AUDIO 1 T", "AUDIO 1", "GIT"), None);
        assert_eq!(follow_name("T1", "", "GIT"), None);
        assert_eq!(take_name(" ", 1), "T1");
        let mut t = Track::new(1, "SYNTH", TrackKind::Instrument);
        assert_eq!(next_take_name(&t), "SYNTH T1");
        for name in ["SYNTH T1", "drawn", "synth t3"] {
            t.clips.push(Arc::new(Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 2,
                start: 0.0,
                name: name.into(),
                mute: false,
                take: 0,
                data: ClipData::Midi {
                    len: 4.0,
                    takes: Vec::new(),
                    looped: None,
                },
            }));
        }
        assert_eq!(next_take_name(&t), "SYNTH T4");
    }

    #[test]
    fn a_project_survives_json() {
        let mut p = Project::new("t");
        let id = p.new_id();
        let mut t = Track::new(id, "A", TrackKind::Instrument);
        t.clips.push(Arc::new(Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: p.new_id(),
            start: 4.0,
            name: "c".into(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len: 4.0,
                takes: vec![MidiTake {
                    notes: vec![Note(0.0, 1.0, 60, 100, 0)],
                    cc: vec![CcLane {
                        cc: 1,
                        key: None,
                        points: vec![(0.0, 0.5)],
                    }],
                }],
            },
        }));
        t.automation.push(Lane {
            target: Target::Param(3, "drive".into()),
            points: vec![(0.0, 0.2)],
            on: true,
        });
        p.tracks.push(Arc::new(t));
        let text = serde_json::to_string_pretty(&p).unwrap();
        let q: Project = serde_json::from_str(&text).unwrap();
        assert_eq!(p, q);
    }
}

#[cfg(test)]
mod note_flag_tests {
    use super::*;

    #[test]
    fn chance_and_ratchet_live_in_the_channel_word_and_old_notes_load() {
        let old: Note = serde_json::from_str("[1.0,0.5,60,100,3]").unwrap();
        assert_eq!(
            (old.ch(), old.chance(), old.ratchet(), old.muted()),
            (3, 100, 1, false)
        );
        assert_eq!(serde_json::to_string(&old).unwrap(), "[1.0,0.5,60,100,3]");
        let mut n = old;
        n.set_chance(40);
        n.set_ratchet(6);
        n.set_muted(true);
        n.set_ch(9);
        assert_eq!(
            (n.ch(), n.chance(), n.ratchet(), n.muted()),
            (9, 40, 6, true)
        );
        let back: Note = serde_json::from_str(&serde_json::to_string(&n).unwrap()).unwrap();
        assert_eq!(back, n);
        n.set_chance(100);
        n.set_ratchet(1);
        n.set_muted(false);
        assert_eq!(n.4, 9);
        let hits: Vec<(f64, f64)> = {
            let mut r = Note(0.0, 1.0, 60, 100, 0);
            r.set_ratchet(2);
            r.hits().collect()
        };
        assert_eq!(hits, vec![(0.0, 0.375), (0.5, 0.375)]);
        assert!(chance_plays(100, 1, 2) && !chance_plays(0, 1, 2));
    }
}

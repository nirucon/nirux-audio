//! The Sample source: your own WAV files (the NIRUSAMPLE library or any
//! folder through the kit's file browser) played from the keys.
//!
//! Files are read and decoded on the loader thread (`live.rs`); the audio
//! thread only receives a finished `SampleData` in an `Arc`. The loader keeps
//! a reference to every sample it handed out while any channel may still use
//! it, so the audio thread never frees sample memory.
use super::stretch::Stretcher;
use crate::engines::drone::dsp::{Rng, Walk};
use std::sync::Arc;

/// A decoded sample, stereo (mono files are copied to both sides).
#[derive(Default)]
pub struct SampleData {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub rate: f32,
    /// The file it came from.
    pub path: String,
    /// A PULSE pad's round robin layers (0.23): each layer's frames in
    /// `l`, one after the other; empty: one layer, the whole sample.
    pub layers: Vec<(usize, usize)>,
    /// Round robin order: random (seeded) instead of in turn.
    pub rr_random: bool,
}

impl SampleData {
    pub fn len(&self) -> usize {
        self.l.len().min(self.r.len())
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Decode an audio file (WAV, and since 0.23 AIFF, FLAC, Ogg Vorbis and
/// MP3: `audiofile`).
#[cfg(feature = "decoders")]
pub fn load(path: &str) -> Result<SampleData, String> {
    let (mut ch, rate) =
        crate::audiofile::decode(std::path::Path::new(path)).map_err(|e| format!("{path}: {e}"))?;
    let l = if ch.is_empty() {
        Vec::new()
    } else {
        ch.remove(0)
    };
    let r = if ch.is_empty() {
        l.clone()
    } else {
        ch.remove(0)
    };
    if l.is_empty() {
        return Err("empty file".into());
    }
    Ok(SampleData {
        l,
        r,
        rate: rate.max(1) as f32,
        path: path.to_string(),
        ..Default::default()
    })
}

pub const LOOP: usize = 0;
pub const ONE_PASS: usize = 1;
pub const REVERSE: usize = 2;
pub const HALF: usize = 3;
pub const PING_PONG: usize = 4;
pub const FIXED: usize = 5;

/// The key the sample sounds at its own pitch.
pub const ROOT: f32 = 60.0;
const NVOICE: usize = 8;
/// Loop crossfade (seconds).
pub const XFADE_S: f32 = 0.08;

#[derive(Clone, Copy, Default)]
struct Voice {
    active: bool,
    key: u8,
    gate: bool,
    pos: f64,
    dir: f64,
    rate: f64,
    env: f32,
    vel: f32,
    order: u64,
}

pub struct Sampler {
    sr: f32,
    pub data: Option<Arc<SampleData>>,
    voices: [Voice; NVOICE],
    order: u64,
    pub mode: usize,
    start: f32,
    drift_amt: f32,
    att: f32,
    rel: f32,
    drift: Walk,
    rng: Rng,
    bend: f32,
    /// Stretch (1 = off): the voices play through the stretcher.
    pub stretch: f32,
    st: Box<Stretcher>,
    stretching: bool,
}

impl Sampler {
    pub fn new(sr: f32) -> Self {
        let mut rng = Rng::new(0x5a3);
        Sampler {
            sr,
            data: None,
            voices: [Voice::default(); NVOICE],
            order: 0,
            mode: LOOP,
            start: 0.0,
            drift_amt: 0.0,
            att: 0.01,
            rel: 0.01,
            drift: Walk::new(&mut rng),
            rng,
            bend: 0.0,
            stretch: 1.0,
            st: Box::new(Stretcher::new(sr)),
            stretching: false,
        }
    }

    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            v.active = false;
        }
        self.st.reset();
        self.rng = Rng::new(0x5a3);
        self.drift = Walk::new(&mut self.rng);
    }

    pub fn idle(&self) -> bool {
        !self.voices.iter().any(|v| v.active) && self.st.idle()
    }

    fn start_pos(&self, len: f64) -> f64 {
        self.start as f64 * 0.9 * len
    }

    /// Settings: mode (voice), start (character 0..1), drift (motion
    /// 0..1), attack and release (seconds), bend (semitones).
    pub fn set(
        &mut self,
        mode: usize,
        start: f32,
        drift: f32,
        attack: f32,
        release: f32,
        bend: f32,
    ) {
        self.mode = mode.min(FIXED);
        self.start = start.clamp(0.0, 1.0);
        self.drift_amt = drift.clamp(0.0, 1.0);
        self.att = 1.0 / (attack.max(0.002) * self.sr);
        self.rel = 6.9 / (release.max(0.005) * self.sr);
        self.bend = bend;
    }

    pub fn note_on(&mut self, key: u8, vel: f32) {
        let Some(d) = self.data.as_ref() else {
            return;
        };
        let len = d.len() as f64;
        if self.stretching {
            let p = self.start_pos(len);
            self.st.note_on(key, vel, p);
            return;
        }
        self.order += 1;
        let slot = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| {
                // Steal the oldest.
                let mut best = 0;
                for i in 1..NVOICE {
                    if self.voices[i].order < self.voices[best].order {
                        best = i;
                    }
                }
                best
            });
        let reverse = self.mode == REVERSE;
        let start = self.start as f64 * 0.9 * len;
        self.voices[slot] = Voice {
            active: true,
            key,
            gate: true,
            pos: if reverse { len - 1.0 - start } else { start },
            dir: if reverse { -1.0 } else { 1.0 },
            rate: 1.0,
            env: 0.0,
            vel,
            order: self.order,
        };
    }

    pub fn note_off(&mut self, key: u8) {
        for v in self.voices.iter_mut() {
            if v.active && v.key == key {
                v.gate = false;
            }
        }
        self.st.note_off(key);
    }

    pub fn all_off(&mut self) {
        for v in self.voices.iter_mut() {
            v.gate = false;
        }
        self.st.release_all();
    }

    /// Add the voices into `l` and `r` at `gain`.
    pub fn render(&mut self, gain: f32, l: &mut [f32], r: &mut [f32]) {
        let Some(d) = self.data.clone() else {
            return;
        };
        let n = l.len().min(r.len());
        let len = d.len();
        if len < 4 {
            return;
        }
        let dt = n as f32 / self.sr;
        let drift = (self.drift.step(&mut self.rng, dt, 7.0) - 0.5) * 0.4 * self.drift_amt;
        // Stretch on or off: the held keys move to the other player (the
        // old voices release, so it glides rather than clicks).
        let want = self.stretch > 1.01;
        if want != self.stretching {
            self.stretching = want;
            if want {
                let p = self.start_pos(len as f64);
                for i in 0..NVOICE {
                    let v = self.voices[i];
                    if v.active && v.gate {
                        self.voices[i].gate = false;
                        self.st.note_on(v.key, v.vel, p);
                    }
                }
            } else {
                let mut held = [(0u8, 0f32); super::stretch::NVOICE];
                let mut nh = 0;
                self.st.held(|k, v| {
                    held[nh] = (k, v);
                    nh += 1;
                });
                self.st.release_all();
                for &(k, v) in &held[..nh] {
                    self.note_on(k, v);
                }
            }
        }
        if !self.st.idle() {
            let (att, rel, st) = (self.att, self.rel, self.stretch);
            let (mode, bend, sr) = (self.mode, self.bend, self.sr);
            let rate_of = |k: u8| key_rate(&d, sr, mode, bend + drift, k);
            self.st.render(&d, rate_of, st, gain, att, rel, l, r);
        }
        let base = d.rate as f64 / self.sr as f64;
        let xf = ((XFADE_S * d.rate) as usize).min(len / 4).max(1) as f64;
        let lenf = len as f64;
        let mode = self.mode;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let semis = if mode == FIXED {
                0.0
            } else {
                v.key as f32 - ROOT
            } + self.bend
                + drift;
            let half = if mode == HALF { 0.5 } else { 1.0 };
            v.rate = base * half * (semis as f64 / 12.0).exp2();
            let g = gain * (0.25 + 0.75 * v.vel);
            for k in 0..n {
                if v.gate {
                    v.env = (v.env + self.att).min(1.0);
                } else {
                    v.env -= v.env * self.rel;
                    if v.env < 1e-5 {
                        v.active = false;
                        break;
                    }
                }
                let (a, b) = read(&d, v.pos);
                // Near a loop end, crossfade with the loop start.
                let (mut a, mut b) = (a, b);
                let looping = matches!(mode, LOOP | HALF | FIXED);
                if looping && v.pos > lenf - xf {
                    let t = ((v.pos - (lenf - xf)) / xf) as f32;
                    let (c, e) = read(&d, v.pos - (lenf - xf));
                    a = a * (1.0 - t) + c * t;
                    b = b * (1.0 - t) + e * t;
                }
                l[k] += a * v.env * g;
                r[k] += b * v.env * g;
                v.pos += v.rate * v.dir;
                match mode {
                    ONE_PASS => {
                        if v.pos >= lenf - 2.0 {
                            v.active = false;
                            break;
                        }
                    }
                    REVERSE => {
                        if v.pos <= 1.0 {
                            v.pos += lenf - 3.0;
                        }
                    }
                    PING_PONG => {
                        if v.pos >= lenf - 2.0 {
                            v.dir = -1.0;
                            v.pos = lenf - 2.0;
                        } else if v.pos <= 1.0 {
                            v.dir = 1.0;
                            v.pos = 1.0;
                        }
                    }
                    _ => {
                        if v.pos >= lenf - 1.0 {
                            v.pos -= lenf - xf;
                        }
                    }
                }
            }
        }
    }
}

/// The playback rate of `key` (sample frames per output frame).
fn key_rate(d: &SampleData, sr: f32, mode: usize, bend: f32, key: u8) -> f64 {
    let semis = if mode == FIXED {
        0.0
    } else {
        key as f32 - ROOT
    } + bend;
    let half = if mode == HALF { 0.5 } else { 1.0 };
    d.rate as f64 / sr as f64 * half * (semis as f64 / 12.0).exp2()
}

/// A cubic (Hermite) read at a fractional position.
#[inline]
fn read(d: &SampleData, pos: f64) -> (f32, f32) {
    let len = d.len();
    let i = pos.floor() as isize;
    let f = (pos - i as f64) as f32;
    let at = |b: &[f32], k: isize| b[k.clamp(0, len as isize - 1) as usize];
    let h = |b: &[f32]| {
        let (y0, y1, y2, y3) = (at(b, i - 1), at(b, i), at(b, i + 1), at(b, i + 2));
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * f + c2) * f + c1) * f + y1
    };
    (h(&d.l), h(&d.r))
}

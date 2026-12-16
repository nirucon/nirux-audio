//! Tape Loop: a user's file or a bounce, six ways.
//!
//! - Synced Loop plays the audio in step with the song while it plays (or
//!   while a key is held when it does not): its place is the song
//!   position (`Play::beats`) around the loop's length (a bounce's
//!   `loop_beats` from its `start_beat`, a file's own length rounded to
//!   whole beats at the tempo). With Darkness, Motion and Texture at 0 it
//!   is transparent: a bounce plays back as it was recorded.
//! - Pitched plays it from the keys at their pitch (root C4), looping.
//! - Stretched plays it many times slower (the shared stretcher), Length
//!   sets how much.
//! - Grain Cloud scatters short grains of it at the keys' pitch around a
//!   slowly moving place; Length sets the grains' length.
//! - Reverse and Half Speed play it backwards or an octave down at half
//!   speed, looping.
//!
//! Motion adds a slow tape wow, Texture tape wear (saturation and a soft
//! hiss under the sound); Darkness is the unit's low-pass. Nothing
//! allocates after `new`.
use super::Play;
use crate::loader::Audio;
use niruaudio::engines::drone::dsp::{soft, Rng};
use niruaudio::engines::sampler::SampleData;
use niruaudio::engines::stretch::Stretcher;

const NV: usize = 8;
const NG: usize = 32;
/// The loop's crossfade for the keyed modes (seconds).
const XF_S: f32 = 0.03;
const ROOT: f32 = 60.0;

pub const SYNCED: usize = 0;
pub const PITCHED: usize = 1;
pub const STRETCHED: usize = 2;
pub const GRAINS: usize = 3;
pub const REVERSE: usize = 4;
pub const HALF: usize = 5;

#[derive(Clone, Copy, Default)]
struct Voice {
    active: bool,
    key: u8,
    gate: bool,
    pos: f64,
    env: f32,
    vel: f32,
    order: u64,
    /// Grain Cloud: where this key's grains come from, and the time to
    /// the next grain (samples).
    scan: f64,
    next: f32,
}

#[derive(Clone, Copy, Default)]
struct Grain {
    active: bool,
    pos: f64,
    rate: f64,
    /// Envelope phase 0..1 and its step.
    ph: f32,
    dph: f32,
    gain: f32,
    pan: f32,
}

pub struct Tape {
    sr: f32,
    v: [Voice; NV],
    g: [Grain; NG],
    order: u64,
    st: Box<Stretcher>,
    rng: Rng,
    /// Synced Loop: place (frames), gate envelope, whether it was placed
    /// from the song in the last slice.
    pos: f64,
    env: f32,
    /// The wow LFO phase and the hiss filter.
    wow_ph: f32,
    hiss: [f32; 2],
    noise: Rng,
    /// Stretched: keys waiting for the audio to start in.
    pend: [(u8, f32); 8],
    npend: usize,
}

impl Tape {
    pub fn new(sr: f32, track: usize) -> Box<Self> {
        Box::new(Tape {
            sr,
            v: [Voice::default(); NV],
            g: [Grain::default(); NG],
            order: 0,
            st: Box::new(Stretcher::new(sr)),
            rng: Rng::new(0x7a9e + track as u32 * 31),
            pos: 0.0,
            env: 0.0,
            wow_ph: 0.0,
            hiss: [0.0; 2],
            noise: Rng::new(0x51 + track as u32),
            pend: [(0, 0.0); 8],
            npend: 0,
        })
    }

    pub fn reset(&mut self) {
        self.v = [Voice::default(); NV];
        self.g = [Grain::default(); NG];
        self.st.reset();
        self.pos = 0.0;
        self.env = 0.0;
        self.wow_ph = 0.0;
        self.hiss = [0.0; 2];
        self.npend = 0;
    }

    /// New audio: whatever plays starts over from a fresh place.
    pub fn new_audio(&mut self) {
        self.g = [Grain::default(); NG];
        self.st.reset();
        for v in self.v.iter_mut() {
            v.pos = 0.0;
            v.scan = 0.0;
        }
        self.pos = 0.0;
    }

    pub fn idle(&self) -> bool {
        !self.busy()
    }

    /// Anything sounding (voices, grains, the stretcher, the loop).
    pub fn busy(&self) -> bool {
        self.env > 1e-6
            || self.npend > 0
            || self.v.iter().any(|v| v.active)
            || self.g.iter().any(|g| g.active)
            || !self.st.idle()
    }

    pub fn note_on(&mut self, p: &Play, key: u8, vel: f32) {
        self.order += 1;
        if p.variant == SYNCED {
            // Keys only open the loop's gate (the unit counts them).
            return;
        }
        if p.variant == STRETCHED {
            // Starts where Texture points in the audio (at the render).
            if self.npend < self.pend.len() {
                self.pend[self.npend] = (key, vel);
                self.npend += 1;
            }
            return;
        }
        let slot = self.v.iter().position(|v| !v.active).unwrap_or_else(|| {
            let mut best = 0;
            for i in 1..NV {
                if self.v[i].order < self.v[best].order {
                    best = i;
                }
            }
            best
        });
        self.v[slot] = Voice {
            active: true,
            key,
            gate: true,
            pos: -1.0,
            env: 0.0,
            vel,
            order: self.order,
            scan: -1.0,
            next: 0.0,
        };
    }

    pub fn note_off(&mut self, key: u8) {
        for v in self.v.iter_mut() {
            if v.active && v.key == key {
                v.gate = false;
            }
        }
        self.st.note_off(key);
        if let Some(i) = self.pend[..self.npend].iter().position(|k| k.0 == key) {
            self.pend.copy_within(i + 1..self.npend, i);
            self.npend -= 1;
        }
    }

    /// Add into `l`/`r`. `cur`: the keys play this unit; `held`: keys
    /// are down in it.
    pub fn render(
        &mut self,
        p: &Play,
        audio: Option<&Audio>,
        cur: bool,
        held: bool,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        let Some(a) = audio.filter(|a| a.len() >= 64) else {
            // Nothing to play: everything stops where it is.
            self.env = 0.0;
            for v in self.v.iter_mut() {
                v.active = false;
            }
            self.g = [Grain::default(); NG];
            self.st.reset();
            self.npend = 0;
            return;
        };
        let d = &a.data;
        let sr = self.sr;
        let att = 1.0 / (p.attack.max(0.001) * sr);
        let rel = 6.9 / ((p.release * p.ring()).max(0.005) * sr);
        // Wow (Motion): a slow pitch wobble, none at 0.
        let wow_hz = 0.35 + 0.5 * p.motion;
        let wow_depth = 0.004 * p.motion * p.motion;
        match p.variant.min(5) {
            SYNCED => self.synced(p, a, cur, held, att, rel, wow_hz, wow_depth, l, r),
            STRETCHED => {
                let len = d.len() as f64;
                let start = (p.texture as f64 * 0.9 * len).min(len - 1.0);
                // Keys that just started begin where Texture points.
                for i in 0..self.npend {
                    let (k, v) = self.pend[i];
                    self.st.note_on(k, v, start);
                }
                self.npend = 0;
                let factor = 2.0 + 30.0 * p.length * p.length;
                let base = d.rate as f64 / sr as f64;
                let rate_of = |k: u8| base * ((k as f64 - ROOT as f64) / 12.0).exp2();
                self.st.render(d, rate_of, factor, 0.9, att, rel, l, r);
            }
            GRAINS => self.grains(p, d, att, rel, l, r),
            mode @ (PITCHED | REVERSE | HALF) => {
                self.keyed(p, d, mode, att, rel, wow_hz, wow_depth, l, r)
            }
            _ => {}
        }
        // Wear (Texture): saturation and a soft hiss under the sound; none
        // at 0 (Synced Loop stays transparent).
        let t = p.texture;
        if t > 0.001 && p.variant != STRETCHED {
            let drive = 1.0 + 2.5 * t;
            let mix = (0.6 * t).min(0.6);
            let hiss = 0.0025 * t * if self.busy() { 1.0 } else { 0.0 };
            for i in 0..n {
                for (s, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                    let w = soft(*x * drive) / drive.sqrt();
                    let nz = self.noise.bi();
                    self.hiss[s] += 0.08 * (nz - self.hiss[s]);
                    *x = *x * (1.0 - mix) + w * mix + self.hiss[s] * hiss;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn synced(
        &mut self,
        p: &Play,
        a: &Audio,
        cur: bool,
        held: bool,
        att: f32,
        rel: f32,
        wow_hz: f32,
        wow_depth: f32,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let d = &a.data;
        let n = l.len().min(r.len());
        let len = d.len() as f64;
        let bpm = p.bpm.max(1.0);
        // The loop in beats: a bounce's, or the file's own length rounded.
        let beats = if a.loop_beats > 0.0 {
            a.loop_beats
        } else {
            (len / d.rate as f64 * bpm / 60.0).round().max(1.0)
        };
        let step = len / (beats * 60.0 / bpm * self.sr as f64);
        if p.playing {
            let ph = ((p.beats - a.start_beat) / beats).rem_euclid(1.0);
            self.pos = ph * len;
        }
        let on = cur && (p.playing || held);
        if !on && self.env < 1e-6 {
            self.env = 0.0;
            if p.playing {
                return;
            }
            // Stopped: keep the place moving with the clock it had.
            self.pos = (self.pos + step * n as f64).rem_euclid(len);
            return;
        }
        let wstep = wow_hz / self.sr;
        for i in 0..n {
            if on {
                self.env = (self.env + att).min(1.0);
            } else {
                self.env -= self.env * rel;
                if self.env < 1e-4 {
                    // -80 dB: the rest of the fade is inaudible.
                    self.env = 0.0;
                }
            }
            let mut at = self.pos;
            if wow_depth > 0.0 {
                self.wow_ph = (self.wow_ph + wstep).fract();
                let w = (self.wow_ph * std::f32::consts::TAU).sin();
                at += (w * wow_depth * self.sr) as f64;
            }
            let (x, y) = read_wrap(d, at);
            l[i] += x * self.env;
            r[i] += y * self.env;
            self.pos += step;
            if self.pos >= len {
                self.pos -= len;
            }
        }
        if !on && self.env < 1e-6 {
            self.env = 0.0;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn keyed(
        &mut self,
        p: &Play,
        d: &SampleData,
        mode: usize,
        att: f32,
        rel: f32,
        wow_hz: f32,
        wow_depth: f32,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        let full = d.len() as f64;
        // Length: how much of the audio loops (all of it from 50 %).
        let len = (full * (0.15 + 1.7 * p.length as f64).min(1.0)).max(64.0);
        let xf = ((XF_S * d.rate) as f64).min(len / 4.0).max(1.0);
        let base = d.rate as f64 / self.sr as f64;
        self.wow_ph = (self.wow_ph + wow_hz * n as f32 / self.sr).fract();
        let wow = 1.0 + (wow_depth * 6.0 * (self.wow_ph * std::f32::consts::TAU).sin()) as f64;
        let bend = (p.bend + p.tune * 0.01) as f64;
        for v in self.v.iter_mut().filter(|v| v.active) {
            let semis = v.key as f64 - ROOT as f64 + bend;
            let half = if mode == HALF { 0.5 } else { 1.0 };
            let rate = base * half * (semis / 12.0).exp2() * wow;
            let dir = if mode == REVERSE { -1.0 } else { 1.0 };
            if v.pos < 0.0 {
                v.pos = if mode == REVERSE { len - 2.0 } else { 0.0 };
            }
            let g = 0.3 + 0.7 * v.vel;
            for i in 0..n {
                if v.gate {
                    v.env = (v.env + att).min(1.0);
                } else {
                    v.env -= v.env * rel;
                    if v.env < 1e-5 {
                        v.active = false;
                        break;
                    }
                }
                // Forward: near the end, crossfade with the start; reverse:
                // near the start, with the end.
                let (mut a, mut b) = read_wrap(d, v.pos);
                if dir > 0.0 && v.pos > len - xf {
                    let t = ((v.pos - (len - xf)) / xf) as f32;
                    let (c, e) = read_wrap(d, v.pos - (len - xf));
                    a = a * (1.0 - t) + c * t;
                    b = b * (1.0 - t) + e * t;
                } else if dir < 0.0 && v.pos < xf {
                    let t = ((xf - v.pos) / xf) as f32;
                    let (c, e) = read_wrap(d, v.pos + (len - xf));
                    a = a * (1.0 - t) + c * t;
                    b = b * (1.0 - t) + e * t;
                }
                l[i] += a * v.env * g;
                r[i] += b * v.env * g;
                v.pos += rate * dir;
                if dir > 0.0 && v.pos >= len {
                    v.pos -= len - xf;
                } else if dir < 0.0 && v.pos <= 0.0 {
                    v.pos += len - xf;
                }
            }
        }
    }

    fn grains(
        &mut self,
        p: &Play,
        d: &SampleData,
        att: f32,
        rel: f32,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        let sr = self.sr;
        let len = d.len() as f64;
        let base = d.rate as f64 / sr as f64;
        // Length: the grains' length (40 ms .. 0.5 s); Motion: how fast
        // the place drifts and how far grains scatter around it.
        let glen = 0.04 + 0.46 * p.length * p.length;
        let every = glen * sr / 4.0;
        let scatter = (0.02 + 0.3 * p.motion) as f64 * sr as f64;
        let drift = base * (0.05 + 0.4 * p.motion as f64);
        let bend = (p.bend + p.tune * 0.01) as f64;
        for vi in 0..NV {
            if !self.v[vi].active {
                continue;
            }
            let v = &mut self.v[vi];
            if v.scan < 0.0 {
                v.scan = p.texture as f64 * 0.9 * len;
            }
            if v.gate {
                v.env = (v.env + att * n as f32).min(1.0);
            } else {
                v.env -= v.env * (rel * n as f32).min(1.0);
                if v.env < 1e-5 {
                    v.active = false;
                    continue;
                }
            }
            v.scan = (v.scan + drift * n as f64).rem_euclid(len);
            v.next -= n as f32;
            if v.next > 0.0 {
                continue;
            }
            v.next += every * (0.6 + 0.8 * self.rng.unit());
            let (key, vel, env, scan) = (v.key, v.vel, v.env, v.scan);
            if let Some(g) = self.g.iter_mut().find(|g| !g.active) {
                let semis = key as f64 - ROOT as f64 + bend;
                // Now and then an octave up or down, softer.
                let u = self.rng.unit();
                let oct = if u < 0.12 {
                    -12.0
                } else if u > 0.94 {
                    12.0
                } else {
                    0.0
                };
                let at = scan + scatter * self.rng.bi() as f64;
                *g = Grain {
                    active: true,
                    pos: at.rem_euclid(len),
                    rate: base * ((semis + oct) / 12.0).exp2(),
                    ph: 0.0,
                    dph: 1.0 / (glen * sr),
                    gain: env * (0.3 + 0.7 * vel) * if oct == 0.0 { 1.0 } else { 0.6 },
                    pan: 0.5 + 0.35 * self.rng.bi(),
                };
            }
        }
        for g in self.g.iter_mut().filter(|g| g.active) {
            let gl = g.gain * (1.0 - g.pan).sqrt() * 0.7;
            let gr = g.gain * g.pan.sqrt() * 0.7;
            for i in 0..n {
                // A raised-cosine window.
                let w = 0.5 - 0.5 * (g.ph * std::f32::consts::TAU).cos();
                let (a, b) = read_wrap(d, g.pos);
                let m = 0.5 * (a + b);
                l[i] += (0.6 * a + 0.4 * m) * w * gl;
                r[i] += (0.6 * b + 0.4 * m) * w * gr;
                g.pos += g.rate;
                if g.pos >= len {
                    g.pos -= len;
                }
                g.ph += g.dph;
                if g.ph >= 1.0 {
                    g.active = false;
                    break;
                }
            }
        }
    }
}

/// A cubic (Hermite) read at a fractional place, wrapping around the
/// audio (a loop is seamless). Whole places read the sample exactly.
#[inline]
fn read_wrap(d: &SampleData, pos: f64) -> (f32, f32) {
    let len = d.len() as isize;
    let fl = pos.floor();
    let i = fl as isize;
    let f = (pos - fl) as f32;
    let at = |b: &[f32], k: isize| b[k.rem_euclid(len) as usize];
    if f == 0.0 {
        return (at(&d.l, i), at(&d.r, i));
    }
    let h = |b: &[f32]| {
        let (y0, y1, y2, y3) = (at(b, i - 1), at(b, i), at(b, i + 1), at(b, i + 2));
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * f + c2) * f + c1) * f + y1
    };
    (h(&d.l), h(&d.r))
}

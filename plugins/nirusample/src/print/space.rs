//! The time-based printed effects: modulation (chorus, flanger, phaser),
//! echoes and reverbs, convolution, pitch and time (phase vocoder, WSOLA,
//! varispeed), granular textures, formant shift, resonators and combs.
//!
//! The reverbs are a condensed copy of the Hadamard feedback delay network
//! in plugins/nirusample/src/fx.rs (itself from NIRUVERB,
//! plugins/niruverb/src/reverb.rs): eight modulated lines, input
//! diffusers, a low-pass in every line and an orthonormal mix. The
//! convolution learns from plugins/niruspace/src/conv.rs (two signals in
//! one complex FFT); offline it is one overlap-add with long blocks.
//!
//! Every render is deterministic (fixed noise seeds), reports progress
//! and returns early when the job is cancelled.
// `is_multiple_of` is newer than the MSRV (1.85).
#![allow(
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::manual_is_multiple_of
)]

use super::{trim_tail, Effect, Knob, MAX_TAIL_S};
use crate::audio::{Audio, Job};
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::dsp::{DenormalGuard, Noise};
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Mutex, OnceLock};

// ------------------------------------------------------------ the list

const fn mix(default: f32) -> Knob {
    Knob::new("Mix", 0.0, 100.0, default, "%")
}

const CHORUS: &[Knob] = &[
    Knob::new("Rate", 0.05, 5.0, 0.6, "Hz").log(),
    Knob::new("Depth", 0.1, 10.0, 2.5, "ms").log(),
    Knob::new("Voices", 1.0, 4.0, 2.0, ""),
    Knob::new("Width", 0.0, 100.0, 80.0, "%"),
    mix(50.0),
];
const FLANGER: &[Knob] = &[
    Knob::new("Rate", 0.02, 5.0, 0.25, "Hz").log(),
    Knob::new("Depth", 0.0, 100.0, 70.0, "%"),
    Knob::new("Manual", 0.1, 10.0, 2.0, "ms").log(),
    Knob::new("Feedback", -95.0, 95.0, 50.0, "%"),
    mix(50.0),
];
const PHASER: &[Knob] = &[
    Knob::new("Rate", 0.02, 8.0, 0.4, "Hz").log(),
    Knob::new("Depth", 0.0, 100.0, 80.0, "%"),
    Knob::choice("Stages", &["4", "6", "8", "12"], 1),
    Knob::new("Feedback", -90.0, 90.0, 40.0, "%"),
    mix(50.0),
];
const DELAY: &[Knob] = &[
    Knob::new("Time", 1.0, 2000.0, 375.0, "ms").log(),
    Knob::new("Feedback", 0.0, 95.0, 40.0, "%"),
    Knob::new("Tone", 0.0, 100.0, 60.0, "%"),
    Knob::choice("Ping-pong", &["Off", "On"], 0),
    mix(35.0),
];
const TAPE: &[Knob] = &[
    Knob::new("Time", 30.0, 1200.0, 320.0, "ms").log(),
    Knob::new("Feedback", 0.0, 120.0, 55.0, "%"),
    Knob::new("Wow", 0.0, 100.0, 30.0, "%"),
    Knob::new("Age", 0.0, 100.0, 40.0, "%"),
    mix(35.0),
];
const DARK: &[Knob] = &[
    Knob::new("Size", 0.0, 100.0, 60.0, "%"),
    Knob::new("Decay", 0.3, 12.0, 3.5, "s").log(),
    Knob::new("Tone", 0.0, 100.0, 30.0, "%"),
    Knob::new("Pre-delay", 0.0, 250.0, 20.0, "ms"),
    Knob::new("Width", 0.0, 100.0, 100.0, "%"),
    mix(30.0),
];
const REVERB: &[Knob] = &[
    Knob::choice("Type", &["Room", "Hall", "Plate", "Cathedral"], 1),
    Knob::new("Size", 0.0, 100.0, 50.0, "%"),
    Knob::new("Decay", 0.2, 12.0, 2.2, "s").log(),
    Knob::new("Damping", 0.0, 100.0, 40.0, "%"),
    Knob::new("Pre-delay", 0.0, 250.0, 10.0, "ms"),
    mix(30.0),
];
const CONV: &[Knob] = &[
    mix(35.0),
    Knob::new("Pre-delay", 0.0, 250.0, 0.0, "ms"),
    Knob::new("Length", 5.0, 100.0, 100.0, "%"),
    Knob::new("Tone", 0.0, 100.0, 100.0, "%"),
];
const REVREV: &[Knob] = &[
    Knob::new("Swell", 0.2, 6.0, 1.5, "s").log(),
    Knob::new("Decay", 0.5, 12.0, 4.0, "s").log(),
    Knob::new("Tone", 0.0, 100.0, 35.0, "%"),
    Knob::new("Dry", 0.0, 100.0, 100.0, "%"),
];
const PITCH: &[Knob] = &[
    Knob::new("Semitones", -24.0, 24.0, 7.0, "st"),
    Knob::new("Cents", -100.0, 100.0, 0.0, "ct"),
    Knob::choice("Mode", &["Smooth", "Tight"], 0),
    Knob::new("Oct Down", 0.0, 100.0, 0.0, "%"),
    mix(100.0),
];
const STRETCH: &[Knob] = &[
    Knob::new("Stretch", 0.25, 4.0, 1.5, "x").log(),
    Knob::choice("Mode", &["Smooth", "Transient"], 0),
];
const VARI: &[Knob] = &[Knob::new("Speed", 0.25, 4.0, 0.75, "x").log()];
const FREEZE: &[Knob] = &[
    Knob::new("Position", 0.0, 100.0, 50.0, "%"),
    Knob::new("Length", 0.5, 30.0, 4.0, "s").log(),
    Knob::new("Grain", 10.0, 500.0, 120.0, "ms").log(),
    Knob::new("Density", 1.0, 16.0, 6.0, ""),
    Knob::new("Spray", 0.0, 100.0, 20.0, "%"),
    Knob::new("Spread", 0.0, 12.0, 0.0, "st"),
];
const SMEAR: &[Knob] = &[
    Knob::new("Grain", 10.0, 300.0, 60.0, "ms").log(),
    Knob::new("Spray", 0.0, 500.0, 40.0, "ms"),
    Knob::new("Density", 1.0, 16.0, 4.0, ""),
    Knob::new("Scatter", 0.0, 12.0, 0.0, "st"),
    mix(70.0),
];
const FORMANT: &[Knob] = &[Knob::new("Shift", -12.0, 12.0, 3.0, "st"), mix(100.0)];
const RESON: &[Knob] = &[
    // A MIDI note number (60 is middle C, 69 is A 440 Hz).
    Knob::new("Note", 24.0, 96.0, 48.0, ""),
    Knob::choice(
        "Chord",
        &["Unison", "Fifth", "Octave", "Minor", "Major", "Sus"],
        0,
    ),
    Knob::new("Decay", 0.1, 10.0, 1.5, "s").log(),
    Knob::new("Tone", 0.0, 100.0, 50.0, "%"),
    mix(50.0),
];
const COMB: &[Knob] = &[
    Knob::new("Delay", 0.2, 50.0, 4.0, "ms").log(),
    Knob::new("Feedback", -98.0, 98.0, 70.0, "%"),
    Knob::new("Damping", 0.0, 100.0, 30.0, "%"),
    mix(50.0),
];

pub static EFFECTS: &[Effect] = &[
    Effect {
        name: "Chorus",
        group: "Modulation",
        help: "Drifting delayed voices, wide stereo",
        knobs: CHORUS,
        tail: false,
        render: chorus,
    },
    Effect {
        name: "Flanger",
        group: "Modulation",
        help: "A swept short delay with feedback",
        knobs: FLANGER,
        tail: false,
        render: flanger,
    },
    Effect {
        name: "Phaser",
        group: "Modulation",
        help: "Swept allpass notches",
        knobs: PHASER,
        tail: false,
        render: phaser,
    },
    Effect {
        name: "Delay",
        group: "Space",
        help: "Clean echoes, darker with each repeat",
        knobs: DELAY,
        tail: true,
        render: delay,
    },
    Effect {
        name: "Tape Echo",
        group: "Space",
        help: "Saturated tape repeats with wow; can self-oscillate",
        knobs: TAPE,
        tail: true,
        render: tape_echo,
    },
    Effect {
        name: "Dark Reverb",
        group: "Space",
        help: "A dark stone hall",
        knobs: DARK,
        tail: true,
        render: dark_reverb,
    },
    Effect {
        name: "Reverb",
        group: "Space",
        help: "Room, hall, plate or cathedral",
        knobs: REVERB,
        tail: true,
        render: reverb_fx,
    },
    Effect {
        name: "Convolution",
        group: "Space",
        help: "Reverb from the loaded impulse response",
        knobs: CONV,
        tail: true,
        render: convolution,
    },
    Effect {
        name: "Reverse Reverb",
        group: "Space",
        help: "A reversed swell rising into the sound",
        knobs: REVREV,
        tail: false,
        render: reverse_reverb,
    },
    Effect {
        name: "Pitch Shift",
        group: "Pitch",
        help: "New pitch, same length",
        knobs: PITCH,
        tail: false,
        render: pitch_shift,
    },
    Effect {
        name: "Formant Shift",
        group: "Pitch",
        help: "Moves the formants, keeps the pitch",
        knobs: FORMANT,
        tail: false,
        render: formant_shift,
    },
    Effect {
        name: "Time Stretch",
        group: "Time",
        help: "New length, same pitch",
        knobs: STRETCH,
        tail: false,
        render: time_stretch,
    },
    Effect {
        name: "Varispeed",
        group: "Time",
        help: "Tape speed: pitch and length together",
        knobs: VARI,
        tail: false,
        render: varispeed,
    },
    Effect {
        name: "Granular Freeze",
        group: "Texture",
        help: "Holds one moment as a grain cloud",
        knobs: FREEZE,
        tail: false,
        render: granular_freeze,
    },
    Effect {
        name: "Granular Smear",
        group: "Texture",
        help: "Blurs the sound into scattered grains",
        knobs: SMEAR,
        tail: false,
        render: granular_smear,
    },
    Effect {
        name: "Resonator",
        group: "Texture",
        help: "Tuned strings ring with the sound (Note is MIDI)",
        knobs: RESON,
        tail: true,
        render: resonator,
    },
    Effect {
        name: "Comb",
        group: "Texture",
        help: "A short feedback comb",
        knobs: COMB,
        tail: false,
        render: comb,
    },
];

// ------------------------------------------------------------ helpers

/// Check the job every this many frames.
const BLOCK: usize = 8192;

/// The knob values in range (a missing or broken value takes the default).
fn values<const N: usize>(v: &[f32], knobs: &[Knob]) -> [f32; N] {
    let mut out = [0.0; N];
    for (i, o) in out.iter_mut().enumerate() {
        let k = &knobs[i];
        let x = v.get(i).copied().unwrap_or(k.default);
        *o = if x.is_finite() {
            x.clamp(k.min, k.max)
        } else {
            k.default
        };
    }
    out
}

/// A selector value as an index below `n`.
fn sel(x: f32, n: usize) -> usize {
    (x.round().max(0.0) as usize).min(n - 1)
}

/// The rate the DSP uses (kept in a sane range).
fn rate(a: &Audio) -> f32 {
    a.rate.clamp(8000.0, 384_000.0)
}

/// Progress and cancel check, every `BLOCK` frames: true when cancelled.
#[inline]
fn tick(job: &Job, i: usize, n: usize, a: f32, b: f32) -> bool {
    if i % BLOCK == 0 {
        job.set(a + (b - a) * i as f32 / n.max(1) as f32);
        return job.cancelled();
    }
    false
}

/// Channel `c`, or the last one (mono feeds both sides).
fn chan(a: &Audio, c: usize) -> &[f32] {
    &a.ch[c.min(a.channels() - 1)]
}

fn chans(a: &Audio) -> Vec<&[f32]> {
    a.ch.iter().map(Vec::as_slice).collect()
}

#[inline]
fn blend(dry: f32, wet: f32, m: f32) -> f32 {
    dry + (wet - dry) * m
}

/// One-pole low-pass coefficient for `hz`.
fn onepole(hz: f32, sr: f32) -> f32 {
    1.0 - (-TAU * hz.min(0.45 * sr) / sr).exp()
}

/// sin(2 pi p), a parabolic approximation (p in cycles).
#[inline]
fn fsin(p: f32) -> f32 {
    let t = 2.0 * (p - p.floor()) - 1.0;
    let y = 4.0 * t * (1.0 - t.abs());
    -(y * (0.775 + 0.225 * y.abs()))
}

/// A soft clipper (tanh-like, unity slope at zero).
#[inline]
fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Phase wrapped to -pi..pi.
#[inline]
fn wrap(x: f32) -> f32 {
    x - TAU * (x * (1.0 / TAU)).round()
}

fn rms(ch: &[Vec<f32>]) -> f32 {
    let mut e = 0.0f64;
    let mut n = 0usize;
    for c in ch {
        e += c.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>();
        n += c.len();
    }
    (e / n.max(1) as f64).sqrt() as f32
}

/// Frames of a tail of `secs` (at most `MAX_TAIL_S`).
fn tail_frames(secs: f32, sr: f32) -> usize {
    (secs.clamp(0.0, MAX_TAIL_S) * sr) as usize
}

/// Trim a tail, fade it out when it was cut at the longest tail, and
/// clear anything not finite.
fn finish(out: Audio, n: usize) -> Audio {
    let max = n + (MAX_TAIL_S * out.rate) as usize;
    let mut o = trim_tail(out, n);
    let len = o.len();
    if len >= max && len > n {
        let f = ((0.3 * o.rate) as usize).min(len - n).max(1);
        for c in o.ch.iter_mut() {
            for i in 0..f {
                c[len - f + i] *= 1.0 - (i + 1) as f32 / f as f32;
            }
        }
    }
    clean(o)
}

fn clean(mut o: Audio) -> Audio {
    for c in o.ch.iter_mut() {
        for x in c.iter_mut() {
            if !x.is_finite() {
                *x = 0.0;
            }
        }
    }
    o
}

/// A power-of-two delay line; offset 0 is the newest sample written.
struct Line {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
}

impl Line {
    fn new(len: usize) -> Line {
        let n = (len + 8).next_power_of_two();
        Line {
            buf: vec![0.0; n],
            mask: n - 1,
            w: 0,
        }
    }

    #[inline]
    fn push(&mut self, x: f32) {
        self.w = (self.w + 1) & self.mask;
        self.buf[self.w] = x;
    }

    #[inline]
    fn at(&self, d: usize) -> f32 {
        self.buf[self.w.wrapping_sub(d) & self.mask]
    }

    /// Linear interpolation at offset `d` (at least 0).
    #[inline]
    fn lin(&self, d: f32) -> f32 {
        let i = d as usize;
        let f = d - i as f32;
        let a = self.at(i);
        a + (self.at(i + 1) - a) * f
    }

    /// Cubic (Hermite) interpolation at offset `d` (at least 1).
    #[inline]
    fn cubic(&self, d: f32) -> f32 {
        let i = d as usize;
        let f = d - i as f32;
        let (pm, p0, p1, p2) = (self.at(i - 1), self.at(i), self.at(i + 1), self.at(i + 2));
        let c1 = 0.5 * (p1 - pm);
        let c2 = pm - 2.5 * p0 + 2.0 * p1 - 0.5 * p2;
        let c3 = 0.5 * (p2 - pm) + 1.5 * (p0 - p1);
        ((c3 * f + c2) * f + c1) * f + p0
    }
}

// ------------------------------------------------------------ modulation

fn chorus(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [rate_hz, depth, voices, width, mix] = values(v, CHORUS);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let voices = (voices.round() as usize).clamp(1, 4);
    let (w, m) = (width * 0.01, mix * 0.01);
    let depth_s = depth * 0.001 * sr;
    let base: [f32; 4] = [7.0, 10.3, 13.1, 16.7].map(|ms| ms * 0.001 * sr);
    let speed = [1.0, 1.13, 0.87, 1.27];
    let len = (0.03 * sr) as usize + 16;
    let mut lines = [Line::new(len), Line::new(len)];
    let src = [chan(a, 0), chan(a, 1)];
    let mut out = vec![vec![0.0f32; n]; 2];
    let mut ph = [0.0f32, 0.25, 0.5, 0.75];
    let inc = rate_hz / sr;
    let gain = 1.0 / (voices as f32).sqrt();
    for i in 0..n {
        if tick(job, i, n, 0.0, 1.0) {
            return a.clone();
        }
        lines[0].push(src[0][i]);
        lines[1].push(src[1][i]);
        let mut wet = [0.0f32; 2];
        for vi in 0..voices {
            ph[vi] += inc * speed[vi];
            if ph[vi] >= 1.0 {
                ph[vi] -= 1.0;
            }
            for c in 0..2 {
                let p = ph[vi] + c as f32 * 0.25 * w;
                let d = base[vi] + depth_s * 0.5 * (1.0 + fsin(p));
                wet[c] += lines[c].cubic(d.max(1.0));
            }
        }
        for c in 0..2 {
            out[c][i] = blend(src[c][i], wet[c] * gain, m);
        }
    }
    clean(Audio::new(a.rate, out))
}

fn flanger(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [rate_hz, depth, manual, fb, mix] = values(v, FLANGER);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let (dp, fb, m) = (depth * 0.01, fb * 0.01, mix * 0.01);
    let man = manual * 0.001 * sr;
    let inc = rate_hz / sr;
    let norm = 1.0 - 0.5 * fb.abs();
    let mut out = a.clone();
    let nc = a.channels();
    for (c, ch) in out.ch.iter_mut().enumerate() {
        let mut line = Line::new((man * 2.0) as usize + 16);
        let mut ph = 0.25 * c as f32;
        for i in 0..n {
            if tick(job, i, n, c as f32 / nc as f32, (c + 1) as f32 / nc as f32) {
                return a.clone();
            }
            ph += inc;
            if ph >= 1.0 {
                ph -= 1.0;
            }
            let d = (man * (1.0 + 0.9 * dp * fsin(ph))).max(2.0);
            let y = line.cubic(d - 1.0);
            let x = ch[i];
            line.push(x + fb * y);
            ch[i] = blend(x, y * norm, m);
        }
    }
    clean(out)
}

fn phaser(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [rate_hz, depth, stages, fb, mix] = values(v, PHASER);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let ns = [4, 6, 8, 12][sel(stages, 4)];
    let (dp, fb, m) = (depth * 0.01, fb * 0.01, mix * 0.01);
    let inc = rate_hz / sr;
    let mut out = a.clone();
    let nc = a.channels();
    for (c, ch) in out.ch.iter_mut().enumerate() {
        let mut x1 = [0.0f32; 12];
        let mut y1 = [0.0f32; 12];
        let mut last = 0.0f32;
        let mut ph = 0.25 * c as f32;
        let mut k = 0.0f32;
        for i in 0..n {
            if tick(job, i, n, c as f32 / nc as f32, (c + 1) as f32 / nc as f32) {
                return a.clone();
            }
            ph += inc;
            if ph >= 1.0 {
                ph -= 1.0;
            }
            if i % 8 == 0 {
                let f = (180.0 * (dp * 5.5 * 0.5 * (1.0 + fsin(ph))).exp2()).min(0.45 * sr);
                let t = (PI * f / sr).tan();
                k = (t - 1.0) / (t + 1.0);
            }
            let x = ch[i];
            let mut u = x + fb * last;
            for s in 0..ns {
                let y = k * u + x1[s] - k * y1[s];
                x1[s] = u;
                y1[s] = y;
                u = y;
            }
            last = u;
            ch[i] = blend(x, u, m);
        }
    }
    clean(out)
}

// ------------------------------------------------------------ echoes

/// Seconds until echoes with feedback `fb` fall below -90 dB.
fn echo_tail(time_s: f32, fb: f32) -> f32 {
    if fb < 1e-3 {
        time_s + 0.05
    } else if fb >= 0.999 {
        MAX_TAIL_S
    } else {
        time_s * (1.0 + (3.2e-5f32).ln() / fb.ln()) + 0.05
    }
}

fn delay(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [time, fb, tone, pp, mix] = values(v, DELAY);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let (fb, m) = (fb * 0.01, mix * 0.01);
    let pp = sel(pp, 2) == 1;
    let d = ((time * 0.001 * sr).round() as usize).max(1);
    let total = n + tail_frames(echo_tail(d as f32 / sr, fb), sr);
    let lp = if tone >= 99.9 {
        1.0
    } else {
        onepole(600.0 * (tone * 0.05).exp2(), sr)
    };
    let nc = if pp || a.stereo() { 2 } else { 1 };
    let mut out = vec![vec![0.0f32; total]; nc];
    let mut buf = vec![vec![0.0f32; d]; nc];
    let mut st = [0.0f32; 2];
    let mut pos = 0;
    for i in 0..total {
        if tick(job, i, total, 0.0, 1.0) {
            return a.clone();
        }
        for c in 0..nc {
            st[c] += lp * (buf[c][pos] - st[c]);
        }
        let y = st;
        let dry = |c: usize| if i < n { chan(a, c)[i] } else { 0.0 };
        if pp {
            let x = 0.5 * (dry(0) + dry(1));
            buf[0][pos] = x + fb * y[1];
            buf[1][pos] = fb * y[0];
        } else {
            for c in 0..nc {
                buf[c][pos] = dry(c) + fb * y[c];
            }
        }
        for c in 0..nc {
            out[c][i] = dry(c) * (1.0 - m) + y[c] * m;
        }
        pos += 1;
        if pos == d {
            pos = 0;
        }
    }
    finish(Audio::new(a.rate, out), n)
}

fn tape_echo(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [time, fb, wow, age, mix] = values(v, TAPE);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let (fb, wow, age, m) = (fb * 0.01, wow * 0.01, age * 0.01, mix * 0.01);
    let d = time * 0.001 * sr;
    let total = n + tail_frames(echo_tail(time * 0.001, fb.min(0.999)), sr);
    let lpa = onepole(9000.0 * (-age * 2.6).exp2(), sr);
    let hpa = onepole(60.0 + 160.0 * age, sr);
    let nc = a.channels();
    let mut out = vec![vec![0.0f32; total]; nc];
    let hold = (sr / 8.0) as usize;
    for c in 0..nc {
        let src = &a.ch[c];
        let mut line = Line::new((d * 1.05) as usize + 16);
        let mut rng = Noise::new(0x7A9E + c as u32);
        let (mut target, mut drift) = (0.0f32, 0.0f32);
        let drift_a = onepole(2.0, sr);
        let (mut p1, mut p2) = (0.31 * c as f32, 0.17 * c as f32);
        let (mut lp, mut hp) = (0.0f32, 0.0f32);
        for i in 0..total {
            let (lo, hi) = (c as f32 / nc as f32, (c + 1) as f32 / nc as f32);
            if tick(job, i, total, lo, hi) {
                return a.clone();
            }
            if i % hold == 0 {
                target = rng.next();
            }
            drift += drift_a * (target - drift);
            p1 += 0.55 / sr;
            p2 += 6.1 / sr;
            p1 -= p1.floor();
            p2 -= p2.floor();
            let md = wow * (0.0035 * fsin(p1) + 0.0004 * fsin(p2) + 0.002 * drift);
            let y = line.cubic((d * (1.0 + md) - 1.0).max(1.0));
            lp += lpa * (y - lp);
            hp += hpa * (lp - hp);
            let e = lp - hp;
            let x = if i < n { src[i] } else { 0.0 };
            line.push(x + 0.8 * soft(fb * e / 0.8));
            out[c][i] = x * (1.0 - m) + e * m;
        }
    }
    finish(Audio::new(a.rate, out), n)
}

// ------------------------------------------------------------ reverb

const LINES: usize = 8;
/// Line lengths at scale 1 (ms), mutually prime-ish (from fx.rs).
const LINE_MS: [f32; LINES] = [37.3, 43.1, 50.9, 58.7, 66.1, 74.3, 83.9, 97.1];
const AP_MS: [f32; 4] = [4.1, 6.3, 9.7, 13.9];
const LFO_HZ: [f32; LINES] = [0.31, 0.47, 0.53, 0.67, 0.71, 0.83, 0.37, 0.59];
const ER_MS: [f32; 6] = [7.1, 11.3, 17.9, 23.3, 31.7, 41.9];

/// A Schroeder allpass with a fixed buffer.
struct Allpass {
    buf: Vec<f32>,
    w: usize,
}

impl Allpass {
    fn new(len: usize) -> Allpass {
        Allpass {
            buf: vec![0.0; len.max(1)],
            w: 0,
        }
    }

    #[inline]
    fn tick(&mut self, x: f32, g: f32) -> f32 {
        let d = self.buf[self.w];
        let v = x + g * d;
        self.buf[self.w] = v;
        self.w += 1;
        if self.w >= self.buf.len() {
            self.w = 0;
        }
        d - g * v
    }
}

/// The orthonormal 8 point Hadamard transform.
#[inline]
fn fwht8(x: &mut [f32; LINES]) {
    let mut h = 1;
    while h < LINES {
        let mut i = 0;
        while i < LINES {
            for j in i..i + h {
                let (a, b) = (x[j], x[j + h]);
                x[j] = a + b;
                x[j + h] = a - b;
            }
            i += h * 2;
        }
        h *= 2;
    }
    let k = std::f32::consts::FRAC_1_SQRT_2 * 0.5;
    for v in x.iter_mut() {
        *v *= k;
    }
}

/// The settings of one reverb render.
struct Space {
    /// Line length factor.
    scale: f32,
    /// RT60 in seconds.
    decay: f32,
    /// The loop low-pass (Hz).
    cut: f32,
    /// The input low-pass (Hz).
    in_cut: f32,
    /// Input diffusion (allpass gain).
    diff: f32,
    /// Early reflection level.
    er: f32,
    mod_ms: f32,
    width: f32,
    pre: usize,
}

/// The wet signal (two channels, `total` frames) of a feedback delay
/// network fed by `src` (left to the even lines, right to the odd).
/// The injection is scaled by sqrt(1 - g^2) so the wet level hardly
/// depends on the decay. None when cancelled.
fn fdn(
    src: [&[f32]; 2],
    sr: f32,
    sp: &Space,
    total: usize,
    job: &Job,
    a0: f32,
    a1: f32,
) -> Option<[Vec<f32>; 2]> {
    let n = src[0].len();
    let mod_s = sp.mod_ms * 0.001 * sr;
    let mut len = [0.0f32; LINES];
    let mut g = [0.0f32; LINES];
    let mut inj = [0.0f32; LINES];
    for i in 0..LINES {
        len[i] = (LINE_MS[i] * sp.scale * 0.001 * sr).max(8.0);
        g[i] = 10f32.powf(-3.0 * len[i] / (sp.decay.max(0.05) * sr));
        inj[i] = (1.0 - g[i] * g[i]).max(0.0).sqrt();
    }
    let max = (len[LINES - 1] + 2.0 * mod_s) as usize + 8;
    let mut lines: Vec<Line> = (0..LINES).map(|_| Line::new(max)).collect();
    let ds = 0.6 + 0.4 * sp.scale.min(2.0);
    let aps = |s: f32| AP_MS.map(|ms| Allpass::new((ms * s * 0.001 * sr) as usize));
    let mut ap = [aps(ds), aps(ds * 1.13)];
    let da = onepole(sp.cut, sr);
    let ia = onepole(sp.in_cut, sr);
    let mut lp = [0.0f32; LINES];
    let mut in_lp = [0.0f32; 2];
    let mut ph = [0.0f32, 0.13, 0.27, 0.41, 0.55, 0.69, 0.83, 0.97];
    let inv = 1.0 / sr;
    let (wl, wr) = (0.5 * (1.0 + sp.width), 0.5 * (1.0 - sp.width));
    let mut out = [vec![0.0f32; total], vec![0.0f32; total]];
    for s in 0..total {
        if tick(job, s, total, a0, a1) {
            return None;
        }
        let mut inp = [0.0f32; 2];
        let k = s.wrapping_sub(sp.pre);
        for c in 0..2 {
            let x = if s >= sp.pre && k < n { src[c][k] } else { 0.0 };
            in_lp[c] += ia * (x - in_lp[c]);
            let mut v = in_lp[c];
            for a in ap[c].iter_mut() {
                v = a.tick(v, sp.diff);
            }
            inp[c] = v;
        }
        let mut v = [0.0f32; LINES];
        for i in 0..LINES {
            ph[i] += LFO_HZ[i] * inv;
            if ph[i] >= 1.0 {
                ph[i] -= 1.0;
            }
            let x = lines[i].lin(len[i] - 1.0 + mod_s * (1.0 + fsin(ph[i])));
            lp[i] += da * (x - lp[i]);
            v[i] = lp[i] * g[i];
        }
        let ol = 0.5 * (v[0] - v[1] + v[2] - v[3] + v[4] - v[5] + v[6] - v[7]);
        let or = 0.5 * (v[0] + v[1] - v[2] - v[3] + v[4] + v[5] - v[6] - v[7]);
        fwht8(&mut v);
        for i in 0..LINES {
            lines[i].push(v[i] + inj[i] * inp[i & 1]);
        }
        out[0][s] = wl * ol + wr * or;
        out[1][s] = wr * ol + wl * or;
    }
    if sp.er > 0.0 {
        for (j, ms) in ER_MS.iter().enumerate() {
            let d = (ms * sp.scale.sqrt() * 0.001 * sr) as usize + sp.pre;
            let gain = sp.er * 0.5 * 0.85f32.powi(j as i32);
            let c = j & 1;
            let o = &mut out[c];
            for (i, &x) in src[c].iter().enumerate() {
                if i + d >= total {
                    break;
                }
                o[i + d] += gain * x;
            }
        }
    }
    Some(out)
}

/// Dry and wet mixed over the input plus a tail, trimmed.
fn space_out(a: &Audio, sp: &Space, mix: f32, tail_s: f32, job: &Job) -> Audio {
    let n = a.len();
    let sr = rate(a);
    let total = n + tail_frames(tail_s, sr);
    let Some(wet) = fdn([chan(a, 0), chan(a, 1)], sr, sp, total, job, 0.0, 1.0) else {
        return a.clone();
    };
    let out = wet
        .into_iter()
        .enumerate()
        .map(|(c, mut w)| {
            let d = chan(a, c);
            for (i, x) in w.iter_mut().enumerate() {
                let dry = if i < n { d[i] } else { 0.0 };
                *x = dry * (1.0 - mix) + *x * mix;
            }
            w
        })
        .collect();
    finish(Audio::new(a.rate, out), n)
}

fn dark_reverb(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [size, decay, tone, pre, width, mix] = values(v, DARK);
    if a.is_empty() {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let cut = 700.0 * (tone * 0.033).exp2();
    let sp = Space {
        scale: 0.6 + 1.8 * size * 0.01,
        decay,
        cut,
        in_cut: cut * 1.5,
        diff: 0.62,
        er: 0.15,
        mod_ms: 0.4,
        width: width * 0.01,
        pre: (pre * 0.001 * sr) as usize,
    };
    space_out(a, &sp, mix * 0.01, 1.5 * decay + pre * 0.001 + 0.2, job)
}

fn reverb_fx(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [kind, size, decay, damping, pre, mix] = values(v, REVERB);
    if a.is_empty() {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let s = size * 0.01;
    // (scale at size 0, scale range, diffusion, early level, mod ms, cut Hz)
    let (s0, s1, diff, er, mod_ms, cut) = [
        (0.3, 0.6, 0.55, 0.7, 0.15, 9000.0),
        (0.9, 1.0, 0.65, 0.35, 0.4, 7000.0),
        (0.45, 0.5, 0.75, 0.0, 0.25, 14000.0),
        (1.6, 1.4, 0.7, 0.25, 0.5, 5000.0),
    ][sel(kind, 4)];
    let cut = cut * (-damping * 0.03).exp2();
    let sp = Space {
        scale: s0 + s1 * s,
        decay,
        cut,
        in_cut: (cut * 2.0).max(4000.0),
        diff,
        er,
        mod_ms,
        width: 1.0,
        pre: (pre * 0.001 * sr) as usize,
    };
    space_out(a, &sp, mix * 0.01, 1.5 * decay + pre * 0.001 + 0.2, job)
}

fn reverse_reverb(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [swell, decay, tone, dry] = values(v, REVREV);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let sw = (swell * sr) as usize;
    let rev: Vec<Vec<f32>> = (0..2)
        .map(|c| chan(a, c).iter().rev().copied().collect())
        .collect();
    let cut = 900.0 * (tone * 0.03).exp2();
    let sp = Space {
        scale: 1.6,
        decay,
        cut,
        in_cut: cut * 1.5,
        diff: 0.65,
        er: 0.0,
        mod_ms: 0.4,
        width: 1.0,
        pre: 0,
    };
    let total = n + sw;
    let Some(wet) = fdn(
        [rev[0].as_slice(), rev[1].as_slice()],
        sr,
        &sp,
        total,
        job,
        0.0,
        0.95,
    ) else {
        return a.clone();
    };
    // The far end of the tail opens the swell: fade it in.
    let fade = (sw / 4).max(1);
    let d = dry * 0.01;
    let out = wet
        .into_iter()
        .enumerate()
        .map(|(c, mut w)| {
            w.reverse();
            for (i, x) in w.iter_mut().take(fade).enumerate() {
                *x *= i as f32 / fade as f32;
            }
            for (i, &x) in chan(a, c).iter().enumerate() {
                w[sw + i] += d * x;
            }
            w
        })
        .collect();
    clean(Audio::new(a.rate, out))
}

// ------------------------------------------------------------ convolution

static IMPULSE: Mutex<Option<Arc<Audio>>> = Mutex::new(None);

/// Set the impulse response of "Convolution" (None: the built-in dark
/// hall). The studio resamples it to the audio rate first; an IR at
/// another rate is resampled linearly at render time.
pub fn set_impulse(ir: Option<Audio>) {
    let ir = ir.filter(|a| !a.is_empty() && a.rate > 0.0).map(Arc::new);
    *IMPULSE.lock().unwrap_or_else(|e| e.into_inner()) = ir;
}

fn impulse() -> Option<Arc<Audio>> {
    IMPULSE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A deterministic dark hall response: decaying noise that darkens as it
/// fades (2.8 s RT60, stereo).
fn dark_hall(sr: f32) -> Audio {
    let len = (3.2 * sr) as usize;
    let ch = (0..2u32)
        .map(|c| {
            let mut rng = Noise::new(0x5EED_0001 + c);
            let (mut a, mut b) = (0.0f32, 0.0f32);
            (0..len)
                .map(|i| {
                    let t = i as f32 / sr;
                    let env = (-6.9 * t / 2.8).exp() * (1.0 - (-t / 0.006).exp());
                    let k = onepole(400.0 + 5000.0 * (-t / 0.9).exp(), sr);
                    a += k * (rng.next() * env - a);
                    b += k * (a - b);
                    b
                })
                .collect()
        })
        .collect();
    Audio::new(sr, ch)
}

/// The response at the audio rate, cut to `keep` (0..1, faded when cut)
/// and at most `MAX_TAIL_S`, with unit energy.
fn prep_ir(ir: &Audio, sr: f32, keep: f32) -> Vec<Vec<f32>> {
    let ratio = ir.rate as f64 / sr as f64;
    let mut ch: Vec<Vec<f32>> = if (ratio - 1.0).abs() < 1e-6 {
        ir.ch.clone()
    } else {
        let m = ((ir.len() as f64 / ratio).round() as usize).max(1);
        ir.ch
            .iter()
            .map(|c| {
                (0..m)
                    .map(|j| {
                        let t = j as f64 * ratio;
                        let i = t as usize;
                        let f = (t - i as f64) as f32;
                        let a = c.get(i).copied().unwrap_or(0.0);
                        let b = c.get(i + 1).copied().unwrap_or(0.0);
                        a + (b - a) * f
                    })
                    .collect()
            })
            .collect()
    };
    let full = ch[0].len();
    let cap = (MAX_TAIL_S * sr) as usize;
    let len = ((full as f32 * keep).round() as usize).clamp(1, cap.max(1));
    for c in ch.iter_mut() {
        c.truncate(len);
        if len < full {
            let f = (len / 10).max(1);
            for i in 0..f {
                let x = (i + 1) as f32 / f as f32;
                c[len - f + i] *= 0.5 + 0.5 * (PI * x).cos();
            }
        }
    }
    let e = ch
        .iter()
        .map(|c| c.iter().map(|&x| x as f64 * x as f64).sum::<f64>())
        .sum::<f64>()
        / ch.len() as f64;
    if e > 1e-20 {
        let k = (1.0 / e.sqrt()) as f32;
        for c in ch.iter_mut() {
            for x in c.iter_mut() {
                *x *= k;
            }
        }
    }
    ch
}

/// Linear convolution of `x` with `h` (length x + h - 1): overlap-add in
/// long blocks, two blocks per complex FFT (one in the real part, one in
/// the imaginary part). None when cancelled.
fn convolve(x: &[f32], h: &[f32], job: &Job, a0: f32, a1: f32) -> Option<Vec<f32>> {
    let (nx, m) = (x.len(), h.len());
    if nx == 0 || m == 0 {
        return Some(Vec::new());
    }
    let total = nx + m - 1;
    let size = (2 * m)
        .next_power_of_two()
        .max(8192)
        .min(total.next_power_of_two())
        .max(2);
    let l = size - m + 1;
    let fft = Fft::new(size);
    let mut hs = vec![Complex::ZERO; size];
    for (s, &v) in hs.iter_mut().zip(h) {
        s.re = v;
    }
    fft.forward(&mut hs);
    let mut out = vec![0.0f32; total];
    let mut buf = vec![Complex::ZERO; size];
    let blocks = nx.div_ceil(l);
    let mut b = 0;
    while b < blocks {
        job.set(a0 + (a1 - a0) * b as f32 / blocks as f32);
        if job.cancelled() {
            return None;
        }
        buf.fill(Complex::ZERO);
        let s0 = b * l;
        for (i, &v) in x[s0..(s0 + l).min(nx)].iter().enumerate() {
            buf[i].re = v;
        }
        let two = b + 1 < blocks;
        let s1 = s0 + l;
        if two {
            for (i, &v) in x[s1..(s1 + l).min(nx)].iter().enumerate() {
                buf[i].im = v;
            }
        }
        fft.forward(&mut buf);
        for (z, &hk) in buf.iter_mut().zip(&hs) {
            *z = z.mul(hk);
        }
        fft.inverse(&mut buf);
        for (i, z) in buf.iter().enumerate() {
            if s0 + i < total {
                out[s0 + i] += z.re;
            }
            if two && s1 + i < total {
                out[s1 + i] += z.im;
            }
        }
        b += 2;
    }
    Some(out)
}

fn convolution(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let ir = impulse();
    match ir {
        Some(ir) => convolve_with(v, a, job, &ir, 1.0),
        // The dark hall is mostly low end: a little lower for music.
        None => convolve_with(v, a, job, &dark_hall(rate(a)), 0.8),
    }
}

fn convolve_with(v: &[f32], a: &Audio, job: &Job, ir: &Audio, gain: f32) -> Audio {
    let [mix, pre, length, tone] = values(v, CONV);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let m = mix * 0.01;
    let wm = m * gain;
    let h = prep_ir(ir, a.rate.max(1.0), length * 0.01);
    let pre = (pre * 0.001 * sr) as usize;
    let nc = a.channels().max(h.len());
    let total = n + h[0].len() - 1 + pre;
    let lp = (tone < 99.9).then(|| onepole(400.0 * (tone * 0.056).exp2(), sr));
    let mut out = Vec::with_capacity(nc);
    for c in 0..nc {
        let (a0, a1) = (c as f32 / nc as f32, (c + 1) as f32 / nc as f32);
        let x = chan(a, c);
        let Some(wet) = convolve(x, &h[c.min(h.len() - 1)], job, a0, a1) else {
            return a.clone();
        };
        let mut o = vec![0.0f32; total];
        for (i, &d) in x.iter().enumerate() {
            o[i] = d * (1.0 - m);
        }
        let mut st = 0.0f32;
        for (i, &w) in wet.iter().enumerate() {
            let w = match lp {
                Some(k) => {
                    st += k * (w - st);
                    st
                }
                None => w,
            };
            o[i + pre] += w * wm;
        }
        out.push(o);
    }
    finish(Audio::new(a.rate, out), n)
}

// ------------------------------------------------------------ resampling

/// Zero crossings each side of the resampling kernel.
const SINC_TAPS: usize = 16;
/// Kernel table points per zero crossing.
const SINC_OS: usize = 512;

fn bessel_i0(x: f64) -> f64 {
    let (mut s, mut t) = (1.0, 1.0);
    for k in 1..40 {
        t *= (x / (2.0 * k as f64)).powi(2);
        s += t;
    }
    s
}

/// A Kaiser windowed sinc, `SINC_OS` points per zero crossing.
fn sinc_table() -> &'static [f32] {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| {
        let beta = 8.6;
        let n = SINC_TAPS * SINC_OS;
        let mut t: Vec<f32> = (0..=n)
            .map(|i| {
                let u = i as f64 / SINC_OS as f64;
                let s = if i == 0 {
                    1.0
                } else {
                    (std::f64::consts::PI * u).sin() / (std::f64::consts::PI * u)
                };
                let r = u / SINC_TAPS as f64;
                let w = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / bessel_i0(beta);
                (s * w) as f32
            })
            .collect();
        t.push(0.0);
        t
    })
}

/// `out_len` frames read from `x` at `step` input frames per output frame
/// with a windowed sinc (low-passed below the new Nyquist when `step` > 1).
fn resample(x: &[f32], step: f64, out_len: usize) -> Vec<f32> {
    if (step - 1.0).abs() < 1e-9 {
        let mut y = x.to_vec();
        y.resize(out_len, 0.0);
        return y;
    }
    let table = sinc_table();
    let c = 0.97 * (1.0 / step).min(1.0);
    let half = SINC_TAPS as f64 / c;
    let nx = x.len() as isize;
    let os = SINC_OS as f32;
    let cf = c as f32;
    (0..out_len)
        .map(|j| {
            let t = j as f64 * step;
            let lo = ((t - half).ceil() as isize).max(0);
            let hi = ((t + half).floor() as isize).min(nx - 1);
            let mut acc = 0.0f32;
            if lo <= hi {
                let mut u = ((t - lo as f64) * c) as f32;
                for &v in &x[lo as usize..=hi as usize] {
                    let p = u.abs() * os;
                    let k = p as usize;
                    if k + 1 < table.len() {
                        let f = p - k as f32;
                        acc += v * (table[k] + (table[k + 1] - table[k]) * f);
                    }
                    u -= cf;
                }
            }
            acc * cf
        })
        .collect()
}

fn varispeed(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [speed] = values(v, VARI);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let len = ((n as f64 / speed as f64).round() as usize).max(1);
    let mut out = Vec::new();
    for (c, ch) in a.ch.iter().enumerate() {
        job.set(c as f32 / a.channels() as f32);
        if job.cancelled() {
            return a.clone();
        }
        out.push(resample(ch, speed as f64, len));
    }
    clean(Audio::new(a.rate, out))
}

// ------------------------------------------------------------ phase vocoder

/// The power of two nearest `x` (at least 256).
fn pow2_near(x: f32) -> usize {
    let p = (x.max(256.0)).log2().round() as u32;
    1usize << p.min(16)
}

/// Short-time Fourier analysis and overlap-add resynthesis of one or two
/// channels (two share one complex FFT). Synthesis frames sit every
/// `n / 4` output frames; frame `m` reads the input around
/// `m * hop / factor`. `f` edits the half spectra of a frame (one `Vec`
/// per channel, `n / 2 + 1` bins) and gets the analysis hop since the
/// last frame (0 for the first). None when cancelled.
fn stft(
    chs: &[&[f32]],
    n: usize,
    factor: f64,
    out_len: usize,
    job: &Job,
    span: (f32, f32),
    mut f: impl FnMut(&mut [Vec<Complex>], usize),
) -> Option<Vec<Vec<f32>>> {
    let hop = n / 4;
    let half = n / 2;
    let bins = half + 1;
    let fft = Fft::new(n);
    let win = hann(n);
    let nch = chs.len().clamp(1, 2);
    let len = chs[0].len() as isize;
    let norm = 1.0 / 1.5;
    let mut out = vec![vec![0.0f32; out_len]; nch];
    let mut z = vec![Complex::ZERO; n];
    let mut spec = vec![vec![Complex::ZERO; bins]; nch];
    let first = 1 - (n / hop) as isize;
    let last = ((out_len + half) / hop + 1) as isize;
    let frames = (last - first + 1) as f32;
    let mut prev: Option<isize> = None;
    for m in first..=last {
        if (m - first) % 16 == 0 {
            job.set(span.0 + (span.1 - span.0) * (m - first) as f32 / frames);
            if job.cancelled() {
                return None;
            }
        }
        let ts = m * hop as isize;
        let ia = (ts as f64 / factor).round() as isize;
        let base = ia - half as isize;
        for i in 0..n {
            let k = base + i as isize;
            z[i] = if k >= 0 && k < len {
                let k = k as usize;
                let r = if nch == 2 { chs[1][k] } else { 0.0 };
                Complex::new(chs[0][k] * win[i], r * win[i])
            } else {
                Complex::ZERO
            };
        }
        fft.forward(&mut z);
        if nch == 1 {
            spec[0].copy_from_slice(&z[..bins]);
        } else {
            for k in 0..bins {
                let a = z[k];
                let b = z[(n - k) & (n - 1)].conj();
                spec[0][k] = Complex::new(0.5 * (a.re + b.re), 0.5 * (a.im + b.im));
                spec[1][k] = Complex::new(0.5 * (a.im - b.im), -0.5 * (a.re - b.re));
            }
        }
        let delta = prev.map_or(0, |p| (ia - p).max(0) as usize);
        prev = Some(ia);
        f(&mut spec, delta);
        for k in 0..bins {
            let l = spec[0][k];
            let r = if nch == 2 { spec[1][k] } else { Complex::ZERO };
            z[k] = Complex::new(l.re - r.im, l.im + r.re);
            if k > 0 && k < half {
                let (l, r) = (l.conj(), r.conj());
                z[n - k] = Complex::new(l.re - r.im, l.im + r.re);
            }
        }
        fft.inverse(&mut z);
        let o0 = ts - half as isize;
        let i0 = (-o0).max(0) as usize;
        let i1 = ((out_len as isize - o0).max(0) as usize).min(n);
        for i in i0..i1 {
            let o = (o0 + i as isize) as usize;
            let w = win[i] * norm;
            out[0][o] += z[i].re * w;
            if nch == 2 {
                out[1][o] += z[i].im * w;
            }
        }
    }
    Some(out)
}

/// Time stretch by `factor` (output `out_len` frames) with a phase
/// vocoder with identity phase locking. The phases come from the sum of
/// the channels and turn every channel alike, so the stereo image holds.
fn pv_stretch(
    chs: &[&[f32]],
    factor: f64,
    n: usize,
    out_len: usize,
    job: &Job,
    span: (f32, f32),
) -> Option<Vec<Vec<f32>>> {
    let bins = n / 2 + 1;
    let hop = (n / 4) as f32;
    let mut prev_a = vec![0.0f32; bins];
    let mut syn = vec![0.0f32; bins];
    let mut mag = vec![0.0f32; bins];
    let mut pha = vec![0.0f32; bins];
    let mut pv = vec![0.0f32; bins];
    let mut peaks: Vec<usize> = Vec::with_capacity(bins);
    let mut first = true;
    let wk = TAU / n as f32;
    stft(chs, n, factor, out_len, job, span, |spec, delta| {
        let mut top = 0.0f32;
        for k in 0..bins {
            let mut c = spec[0][k];
            if spec.len() == 2 {
                c.re += spec[1][k].re;
                c.im += spec[1][k].im;
            }
            mag[k] = c.norm_sqr();
            pha[k] = c.im.atan2(c.re);
            top = top.max(mag[k]);
        }
        if first {
            syn.copy_from_slice(&pha);
            first = false;
        } else {
            let d = delta.max(1) as f32;
            for k in 0..bins {
                let w = wk * k as f32;
                let inst = w + wrap(pha[k] - prev_a[k] - w * d) / d;
                pv[k] = wrap(syn[k] + inst * hop);
            }
            peaks.clear();
            let floor = top * 1e-9;
            for k in 1..bins - 1 {
                if mag[k] > floor && mag[k] > mag[k - 1] && mag[k] >= mag[k + 1] {
                    peaks.push(k);
                }
            }
            if peaks.is_empty() {
                syn.copy_from_slice(&pv);
            } else {
                let mut j = 0;
                for k in 0..bins {
                    while j + 1 < peaks.len() && peaks[j + 1].abs_diff(k) <= peaks[j].abs_diff(k) {
                        j += 1;
                    }
                    let p = peaks[j];
                    syn[k] = wrap(pv[p] + pha[k] - pha[p]);
                }
            }
        }
        prev_a.copy_from_slice(&pha);
        for k in 1..bins - 1 {
            let (s, c) = (syn[k] - pha[k]).sin_cos();
            let r = Complex::new(c, s);
            for ch in spec.iter_mut() {
                ch[k] = ch[k].mul(r);
            }
        }
    })
}

/// Time stretch by waveform similarity overlap-add: 40 ms grains, each
/// placed where it best continues the last one (within 12 ms). Keeps
/// attacks sharp.
fn wsola(chs: &[&[f32]], factor: f64, sr: f32, out_len: usize, job: &Job) -> Option<Vec<Vec<f32>>> {
    let w = ((0.04 * sr) as usize).max(64) & !1;
    let hop = w / 2;
    let tol = (0.012 * sr) as isize;
    let win = hann(w);
    let len = chs[0].len();
    let pad = (8 * w) as isize + 2 * tol + 16;
    let mut mono = vec![0.0f32; len + 2 * pad as usize];
    for c in chs {
        for (i, &x) in c.iter().enumerate() {
            mono[i + pad as usize] += x / chs.len() as f32;
        }
    }
    let at = |k: isize| -> f32 {
        let i = k + pad;
        if i >= 0 && (i as usize) < mono.len() {
            mono[i as usize]
        } else {
            0.0
        }
    };
    let score = |c: isize, prev: isize, step: usize| -> f32 {
        let (mut xy, mut yy) = (0.0f32, 1e-12f32);
        let mut i = 0;
        while i < hop {
            let t = at(prev + i as isize);
            let y = at(c - hop as isize + i as isize);
            xy += t * y;
            yy += y * y;
            i += step;
        }
        xy / yy.sqrt()
    };
    let mut out = vec![vec![0.0f32; out_len]; chs.len()];
    let frames = out_len / hop + 2;
    let mut prev = 0isize;
    for m in 0..frames {
        if m % 32 == 0 {
            job.set(m as f32 / frames as f32);
            if job.cancelled() {
                return None;
            }
        }
        let ts = (m * hop) as isize;
        let nominal = (ts as f64 / factor).round() as isize;
        let c = if m == 0 {
            nominal
        } else {
            let mut best = (f32::MIN, nominal);
            let mut d = -tol;
            while d <= tol {
                let s = score(nominal + d, prev, 4);
                if s > best.0 {
                    best = (s, nominal + d);
                }
                d += 4;
            }
            let coarse = best.1;
            best = (f32::MIN, coarse);
            for d in -3..=3 {
                let s = score(coarse + d, prev, 1);
                if s > best.0 {
                    best = (s, coarse + d);
                }
            }
            best.1
        };
        let o0 = ts - hop as isize;
        let s0 = c - hop as isize;
        for (ch, o) in chs.iter().zip(out.iter_mut()) {
            for i in 0..w {
                let oi = o0 + i as isize;
                let si = s0 + i as isize;
                if oi < 0 || oi as usize >= out_len || si < 0 || si as usize >= len {
                    continue;
                }
                o[oi as usize] += win[i] * ch[si as usize];
            }
        }
        prev = c;
    }
    Some(out)
}

fn time_stretch(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [factor, mode] = values(v, STRETCH);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let f = factor as f64;
    let len = ((n as f64 * f).round() as usize).max(1);
    let out = if sel(mode, 2) == 0 {
        pv_stretch(&chans(a), f, pow2_near(0.0853 * sr), len, job, (0.0, 1.0))
    } else {
        wsola(&chans(a), f, sr, len, job)
    };
    match out {
        Some(o) => clean(Audio::new(a.rate, o)),
        None => a.clone(),
    }
}

/// Every channel shifted by `ratio` (a frequency factor), length kept:
/// resampled first (pitch and length change like tape), then stretched
/// back to the length with the phase vocoder. The vocoder output always
/// has the input's length, so the cost hardly depends on the ratio.
fn shift(
    a: &Audio,
    ratio: f64,
    n_win: usize,
    job: &Job,
    span: (f32, f32),
) -> Option<Vec<Vec<f32>>> {
    let n = a.len();
    let mid = span.0 + 0.25 * (span.1 - span.0);
    let r_len = (n as f64 / ratio).ceil() as usize + 2;
    let mut fast = Vec::with_capacity(a.channels());
    for c in &a.ch {
        if job.cancelled() {
            return None;
        }
        fast.push(resample(c, ratio, r_len));
    }
    job.set(mid);
    let refs: Vec<&[f32]> = fast.iter().map(Vec::as_slice).collect();
    pv_stretch(&refs, ratio, n_win, n, job, (mid, span.1))
}

fn pitch_shift(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [semi, cents, mode, down, mix] = values(v, PITCH);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let (od, m) = (down * 0.01, mix * 0.01);
    let ratio = ((semi + cents * 0.01) as f64 / 12.0).exp2();
    let n_win = if sel(mode, 2) == 0 {
        pow2_near(0.0853 * sr)
    } else {
        pow2_near(0.0213 * sr)
    };
    let end = if od > 0.0 { 0.6 } else { 1.0 };
    let Some(mut wet) = shift(a, ratio, n_win, job, (0.0, end)) else {
        return a.clone();
    };
    if od > 0.0 {
        let Some(low) = shift(a, ratio * 0.5, n_win, job, (end, 1.0)) else {
            return a.clone();
        };
        let k = 1.0 / (1.0 + od * od).sqrt();
        for (w, l) in wet.iter_mut().zip(&low) {
            for (x, y) in w.iter_mut().zip(l) {
                *x = (*x + od * y) * k;
            }
        }
    }
    for (w, d) in wet.iter_mut().zip(&a.ch) {
        for (x, &y) in w.iter_mut().zip(d) {
            *x = blend(y, *x, m);
        }
    }
    clean(Audio::new(a.rate, wet))
}

fn formant_shift(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [semi, mix] = values(v, FORMANT);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let m = mix * 0.01;
    let alpha = (semi / 12.0).exp2();
    let n_win = pow2_near(0.0427 * sr);
    let bins = n_win / 2 + 1;
    // Lifter: keep quefrencies below 1.2 ms (the envelope, not the pitch).
    let q = ((0.0012 * sr) as usize).clamp(8, n_win / 4);
    let cep = Fft::new(n_win);
    let mut buf = vec![Complex::ZERO; n_win];
    let mut env = vec![0.0f32; bins];
    let out = stft(&chans(a), n_win, 1.0, n, job, (0.0, 1.0), |spec, _| {
        for k in 0..bins {
            let mut c = spec[0][k];
            if spec.len() == 2 {
                c.re += spec[1][k].re;
                c.im += spec[1][k].im;
            }
            let lg = (c.norm_sqr() + 1e-12).ln() * 0.5;
            buf[k] = Complex::new(lg, 0.0);
            if k > 0 && k < bins - 1 {
                buf[n_win - k] = Complex::new(lg, 0.0);
            }
        }
        cep.inverse(&mut buf);
        for (i, z) in buf.iter_mut().enumerate() {
            let qi = i.min(n_win - i);
            let w = if qi < q {
                1.0
            } else if qi < q + q / 2 {
                0.5 + 0.5 * (PI * (qi - q) as f32 / (q / 2) as f32).cos()
            } else {
                0.0
            };
            *z = Complex::new(z.re * w, 0.0);
        }
        cep.forward(&mut buf);
        for k in 0..bins {
            env[k] = buf[k].re;
        }
        for k in 1..bins - 1 {
            let src = k as f32 / alpha;
            let e = if src >= (bins - 1) as f32 {
                env[bins - 1]
            } else {
                let i = src as usize;
                let f = src - i as f32;
                env[i] + (env[i + 1] - env[i]) * f
            };
            let g = (e - env[k]).clamp(-3.5, 3.5).exp();
            for ch in spec.iter_mut() {
                ch[k] = Complex::new(ch[k].re * g, ch[k].im * g);
            }
        }
    });
    let Some(mut wet) = out else {
        return a.clone();
    };
    for (w, d) in wet.iter_mut().zip(&a.ch) {
        for (x, &y) in w.iter_mut().zip(d) {
            *x = blend(y, *x, m);
        }
    }
    clean(Audio::new(a.rate, wet))
}

// ------------------------------------------------------------ granular

/// Add one Hann grain of `env.len()` frames read from `src` at `start`
/// with `ratio` frames per frame, to `out` from `at` (may be negative).
fn grain(src: &[f32], start: f64, ratio: f64, env: &[f32], out: &mut [f32], at: isize) {
    let n = src.len();
    for (i, &e) in env.iter().enumerate() {
        let o = at + i as isize;
        if o < 0 {
            continue;
        }
        if o as usize >= out.len() {
            break;
        }
        let p = start + i as f64 * ratio;
        if p < 0.0 {
            continue;
        }
        let k = p as usize;
        if k + 1 >= n {
            break;
        }
        let f = (p - k as f64) as f32;
        out[o as usize] += e * (src[k] + (src[k + 1] - src[k]) * f);
    }
}

fn grain_env(len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| 0.5 - 0.5 * (TAU * (i as f32 + 0.5) / len as f32).cos())
        .collect()
}

/// Scale `out` to the RMS `target` (silence stays silence).
fn level(out: &mut [Vec<f32>], target: f32) {
    let r = rms(out);
    let k = if r > 1e-9 && target > 0.0 {
        (target / r).min(100.0)
    } else {
        0.0
    };
    for c in out.iter_mut() {
        for x in c.iter_mut() {
            *x *= k;
        }
    }
}

fn granular_freeze(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [pos, length, grain_ms, density, spray, spread] = values(v, FREEZE);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let sr = rate(a);
    let out_len = ((length * sr) as usize).max(1);
    let gl = ((grain_ms * 0.001 * sr) as usize).max(16);
    let env = grain_env(gl);
    let interval = gl as f64 / density as f64;
    let center = pos as f64 * 0.01 * (n - 1) as f64;
    let spray_f = spray as f64 * 0.01 * 0.5 * sr as f64;
    let count = ((out_len + gl) as f64 / interval) as usize + 1;
    let mut rng = Noise::new(0x6A11_F12E);
    let mut out = vec![vec![0.0f32; out_len]; a.channels()];
    for g in 0..count {
        if g % 64 == 0 {
            job.set(0.9 * g as f32 / count as f32);
            if job.cancelled() {
                return a.clone();
            }
        }
        let onset = g as f64 * interval + 0.25 * interval * rng.next() as f64 - gl as f64 * 0.5;
        let ratio = (spread as f64 * rng.next() as f64 / 12.0).exp2();
        let span = gl as f64 * ratio;
        let c = center + spray_f * rng.next() as f64;
        let hi = (n as f64 - 1.0 - span).max(0.0);
        let start = (c - span * 0.5).clamp(0.0, hi);
        for (ch, o) in a.ch.iter().zip(out.iter_mut()) {
            grain(ch, start, ratio, &env, o, onset.round() as isize);
        }
    }
    // The level of the source around the position.
    let r = gl as f64 * 0.5 + spray_f;
    let lo = (center - r).max(0.0) as usize;
    let hi = ((center + r) as usize + 1).min(n);
    let region: Vec<Vec<f32>> =
        a.ch.iter()
            .map(|c| c[lo..hi.max(lo + 1).min(n)].to_vec())
            .collect();
    level(&mut out, rms(&region));
    let f = ((0.01 * sr) as usize).min(out_len / 2).max(1);
    for c in out.iter_mut() {
        for i in 0..f {
            let k = i as f32 / f as f32;
            c[i] *= k;
            c[out_len - 1 - i] *= k;
        }
    }
    clean(Audio::new(a.rate, out))
}

fn granular_smear(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [grain_ms, spray_ms, density, scatter, mix] = values(v, SMEAR);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let sr = rate(a);
    let m = mix * 0.01;
    let gl = ((grain_ms * 0.001 * sr) as usize).max(16);
    let env = grain_env(gl);
    let interval = gl as f64 / density as f64;
    let spray = spray_ms as f64 * 0.001 * sr as f64;
    let count = ((n + gl) as f64 / interval) as usize + 2;
    let mut rng = Noise::new(0x5E4A_12B7);
    let mut out = vec![vec![0.0f32; n]; a.channels()];
    for g in 0..count {
        if g % 64 == 0 {
            job.set(0.9 * g as f32 / count as f32);
            if job.cancelled() {
                return a.clone();
            }
        }
        let onset = g as f64 * interval + 0.25 * interval * rng.next() as f64 - gl as f64 * 0.5;
        let ratio = (scatter as f64 * rng.next() as f64 / 12.0).exp2();
        let span = gl as f64 * ratio;
        let c = onset + gl as f64 * 0.5 + spray * rng.next() as f64;
        let start = c - span * 0.5;
        for (ch, o) in a.ch.iter().zip(out.iter_mut()) {
            grain(ch, start, ratio, &env, o, onset.round() as isize);
        }
    }
    level(&mut out, rms(&a.ch));
    for (w, d) in out.iter_mut().zip(&a.ch) {
        for (x, &y) in w.iter_mut().zip(d) {
            *x = blend(y, *x, m);
        }
    }
    clean(Audio::new(a.rate, out))
}

// ------------------------------------------------------------ resonators

/// Phase delay (frames) of the one-pole low-pass `a` at `w` rad/frame.
fn lp_delay(a: f32, w: f32) -> f32 {
    let b = 1.0 - a;
    (b * w.sin()).atan2(1.0 - b * w.cos()) / w
}

/// Gain of the one-pole low-pass `a` at `w` rad/frame.
fn lp_gain(a: f32, w: f32) -> f32 {
    let b = 1.0 - a;
    a / ((1.0 - b * w.cos()).powi(2) + (b * w.sin()).powi(2)).sqrt()
}

const CHORDS: [&[f32]; 6] = [
    &[0.0],
    &[0.0, 7.0],
    &[0.0, 12.0],
    &[0.0, 3.0, 7.0],
    &[0.0, 4.0, 7.0],
    &[0.0, 5.0, 7.0],
];

fn resonator(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [note, chord, decay, tone, mix] = values(v, RESON);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let m = mix * 0.01;
    let ints = CHORDS[sel(chord, CHORDS.len())];
    let total = n + tail_frames(1.5 * decay + 0.05, sr);
    let hpa = onepole(20.0, sr);
    let nc = a.channels();
    let vg = 1.0 / (ints.len() as f32).sqrt();
    let mut out = vec![vec![0.0f32; total]; nc];
    let mut wets = Vec::with_capacity(nc);
    for c in 0..nc {
        let src = &a.ch[c];
        let mut wet = vec![0.0f32; total];
        for (vi, &iv) in ints.iter().enumerate() {
            let part = (c * ints.len() + vi) as f32 / (nc * ints.len()) as f32;
            let f = (440.0 * ((note + iv - 69.0) / 12.0).exp2()).min(0.4 * sr);
            let period = sr / f;
            let w = TAU * f / sr;
            let la = onepole((1200.0 * (tone * 0.043).exp2()).max(1.5 * f), sr);
            let d = (period - lp_delay(la, w)).max(2.0);
            let g = (10f32.powf(-3.0 * period / (decay * sr)) / lp_gain(la, w)).min(0.9995);
            let ing = (1.0 - g * g).max(0.0).sqrt();
            let mut line = Line::new(d as usize + 4);
            let (mut lp, mut hp) = (0.0f32, 0.0f32);
            for i in 0..total {
                if tick(job, i, total, part, part + 1.0 / (nc * ints.len()) as f32) {
                    return a.clone();
                }
                let x = if i < n { src[i] } else { 0.0 };
                hp += hpa * (x - hp);
                let y = line.lin(d - 1.0);
                lp += la * (y - lp);
                line.push((x - hp) * ing + g * lp);
                wet[i] += lp * vg;
            }
        }
        wets.push(wet);
    }
    // Matched to the input level (at most +24 dB): only what fits the
    // tuning rings, so the raw level depends on the material.
    let k = (rms(&a.ch) / rms(&wets).max(1e-12)).min(16.0);
    for (c, o) in out.iter_mut().enumerate() {
        let src = &a.ch[c];
        for (i, x) in o.iter_mut().enumerate() {
            let dry = if i < n { src[i] } else { 0.0 };
            *x = dry * (1.0 - m) + wets[c][i] * k * m;
        }
    }
    finish(Audio::new(a.rate, out), n)
}

fn comb(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let [delay_ms, fb, damp, mix] = values(v, COMB);
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let _g = DenormalGuard::new();
    let sr = rate(a);
    let (fb, m) = (fb * 0.01, mix * 0.01);
    let d = (delay_ms * 0.001 * sr).max(2.0);
    let la = onepole(20000.0 * (-damp * 0.05).exp2(), sr);
    let norm = (1.0 - fb * fb).max(0.0).sqrt();
    let nc = a.channels();
    let mut out = a.clone();
    for (c, ch) in out.ch.iter_mut().enumerate() {
        let mut line = Line::new(d as usize + 4);
        let mut lp = 0.0f32;
        for i in 0..n {
            if tick(job, i, n, c as f32 / nc as f32, (c + 1) as f32 / nc as f32) {
                return a.clone();
            }
            let x = ch[i];
            let y = line.lin(d - 1.0);
            lp += la * (y - lp);
            let s = x + fb * lp;
            line.push(s);
            ch[i] = blend(x, s * norm, m);
        }
    }
    clean(out)
}

// ------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 24000.0;

    fn find(name: &str) -> &'static Effect {
        EFFECTS.iter().find(|e| e.name == name).unwrap()
    }

    fn defaults(e: &Effect) -> Vec<f32> {
        e.knobs.iter().map(|k| k.default).collect()
    }

    fn with(e: &Effect, set: &[(&str, f32)]) -> Vec<f32> {
        let mut v = defaults(e);
        for (name, x) in set {
            let i = e.knobs.iter().position(|k| k.name == *name).unwrap();
            v[i] = *x;
        }
        v
    }

    fn sine(hz: f32, secs: f32, sr: f32) -> Vec<f32> {
        (0..(secs * sr) as usize)
            .map(|i| 0.5 * (TAU * hz * i as f32 / sr).sin())
            .collect()
    }

    fn test_audio(secs: f32, stereo: bool) -> Audio {
        let mut rng = Noise::new(9);
        let n = (secs * SR) as usize;
        let l: Vec<f32> = (0..n)
            .map(|i| 0.3 * (TAU * 330.0 * i as f32 / SR).sin() + 0.1 * rng.next())
            .collect();
        if stereo {
            let r = l.iter().map(|x| x * 0.8 + 0.05 * rng.next()).collect();
            Audio::new(SR, vec![l, r])
        } else {
            Audio::new(SR, vec![l])
        }
    }

    /// Frequency of a tone from rising zero crossings in the middle part.
    fn freq(x: &[f32], sr: f32) -> f32 {
        let (a, b) = (x.len() / 5, x.len() * 4 / 5);
        let mut first = None;
        let mut last = 0.0;
        let mut count = 0;
        for i in a..b {
            if x[i - 1] < 0.0 && x[i] >= 0.0 {
                let t = (i - 1) as f64 + (-x[i - 1] / (x[i] - x[i - 1])) as f64;
                if first.is_none() {
                    first = Some(t);
                } else {
                    count += 1;
                }
                last = t;
            }
        }
        (count as f64 * sr as f64 / (last - first.unwrap())) as f32
    }

    fn render(e: &Effect, v: &[f32], a: &Audio) -> Audio {
        (e.render)(v, a, &Job::new())
    }

    fn finite(a: &Audio) -> bool {
        a.ch.iter().flatten().all(|x| x.is_finite())
    }

    #[test]
    fn the_list_is_well_formed() {
        assert_eq!(EFFECTS.len(), 17);
        for (i, e) in EFFECTS.iter().enumerate() {
            assert!(e.knobs.len() <= super::super::MAX_KNOBS, "{}", e.name);
            assert!(!e.knobs.is_empty());
            assert!(e.help.len() < 60, "{}", e.name);
            assert!(EFFECTS[i + 1..].iter().all(|o| o.name != e.name));
            for k in e.knobs {
                assert!(
                    k.min < k.max && k.default >= k.min && k.default <= k.max,
                    "{} {}",
                    e.name,
                    k.name
                );
                assert!(!k.log || k.min > 0.0);
            }
            for t in [e.name, e.help, e.group] {
                assert!(!t.contains('\u{2013}') && !t.contains('\u{2014}'));
            }
        }
    }

    #[test]
    fn every_effect_is_sane() {
        let a = test_audio(0.4, false);
        let s = test_audio(0.3, true);
        let quiet = Audio::silence(SR, 2, 6000);
        for e in EFFECTS {
            let n_out = |len: usize| -> (usize, usize) {
                match e.name {
                    "Time Stretch" => ((len as f32 * 1.5).round() as usize, 0),
                    "Varispeed" => ((len as f32 / 0.75).round() as usize, 0),
                    "Granular Freeze" => ((4.0 * SR) as usize, 0),
                    "Reverse Reverb" => (len + (1.5 * SR) as usize, 0),
                    _ if e.tail => (len, (MAX_TAIL_S * SR) as usize),
                    _ => (len, 0),
                }
            };
            for inp in [&a, &s] {
                let o = render(e, &defaults(e), inp);
                assert!(finite(&o), "{}", e.name);
                let (len, tail) = n_out(inp.len());
                assert!(
                    o.len() >= len && o.len() <= len + tail,
                    "{} {}",
                    e.name,
                    o.len()
                );
                assert!(o.channels() >= inp.channels(), "{}", e.name);
                assert!(o.peak() < 8.0 && o.peak() > 1e-3, "{} {}", e.name, o.peak());
            }
            let o = render(e, &defaults(e), &quiet);
            assert!(o.peak() < 1e-6, "{} silence", e.name);
            if e.tail {
                assert_eq!(o.len(), quiet.len(), "{} silent tail", e.name);
            }
            let lo: Vec<f32> = e.knobs.iter().map(|k| k.min).collect();
            let hi: Vec<f32> = e.knobs.iter().map(|k| k.max).collect();
            let bad = vec![f32::NAN; e.knobs.len()];
            for v in [lo, hi, bad, vec![]] {
                let short = s.slice(0, 2400);
                let o = render(e, &v, &short);
                assert!(finite(&o), "{} extreme {:?}", e.name, v);
                assert!(o.peak() < 20.0, "{} extreme {:?} {}", e.name, v, o.peak());
            }
        }
    }

    #[test]
    fn effects_start_settled() {
        // A fade-in input: the first frames stay quiet.
        let n = 4800;
        let x: Vec<f32> = (0..n)
            .map(|i| (i as f32 / n as f32) * (TAU * 220.0 * i as f32 / SR).sin())
            .collect();
        let a = Audio::new(SR, vec![x]);
        for e in EFFECTS {
            if matches!(
                e.name,
                "Granular Freeze" | "Granular Smear" | "Reverse Reverb"
            ) {
                continue;
            }
            let o = render(e, &defaults(e), &a);
            let head =
                o.ch.iter()
                    .map(|c| c[..48].iter().fold(0.0f32, |m, v| m.max(v.abs())))
                    .fold(0.0, f32::max);
            assert!(head < 0.05, "{} {}", e.name, head);
        }
    }

    #[test]
    fn cancel_returns_early() {
        let a = test_audio(0.2, true);
        let job = Job::new();
        job.cancel();
        for e in EFFECTS {
            let o = (e.render)(&defaults(e), &a, &job);
            assert!(finite(&o), "{}", e.name);
        }
    }

    #[test]
    fn pitch_shift_moves_the_tone() {
        let sr = 48000.0;
        let a = Audio::new(sr, vec![sine(440.0, 1.0, sr)]);
        let e = find("Pitch Shift");
        for (st, mode, want) in [
            (12.0, 0.0, 880.0),
            (-12.0, 0.0, 220.0),
            (12.0, 1.0, 880.0),
            (7.0, 0.0, 659.255),
        ] {
            let o = render(e, &with(e, &[("Semitones", st), ("Mode", mode)]), &a);
            assert_eq!(o.len(), a.len());
            let f = freq(&o.ch[0], sr);
            assert!((f / want - 1.0).abs() < 0.005, "{st} {mode}: {f}");
            let r = rms(&o.ch[..]);
            assert!(r > 0.25 && r < 0.5, "{st}: level {r}");
        }
        let o = render(e, &with(e, &[("Semitones", 0.0), ("Oct Down", 100.0)]), &a);
        assert!(finite(&o) && o.len() == a.len());
    }

    #[test]
    fn time_stretch_keeps_the_pitch() {
        let sr = 48000.0;
        let a = Audio::new(sr, vec![sine(440.0, 0.8, sr)]);
        let e = find("Time Stretch");
        for (x, mode) in [(2.0, 0.0), (2.0, 1.0), (0.5, 0.0), (0.5, 1.0)] {
            let o = render(e, &with(e, &[("Stretch", x), ("Mode", mode)]), &a);
            assert_eq!(o.len(), (a.len() as f32 * x).round() as usize);
            let f = freq(&o.ch[0], sr);
            assert!((f / 440.0 - 1.0).abs() < 0.005, "{x} {mode}: {f}");
        }
        let s = Audio::new(sr, vec![sine(440.0, 0.5, sr), sine(440.0, 0.5, sr)]);
        let o = render(e, &with(e, &[("Stretch", 1.5)]), &s);
        assert_eq!(o.channels(), 2);
        assert!((freq(&o.ch[1], sr) / 440.0 - 1.0).abs() < 0.005);
    }

    #[test]
    fn varispeed_is_tape_speed() {
        let sr = 48000.0;
        let a = Audio::new(sr, vec![sine(440.0, 0.5, sr)]);
        let e = find("Varispeed");
        let o = render(e, &[2.0], &a);
        assert_eq!(o.len(), a.len() / 2);
        assert!((freq(&o.ch[0], sr) / 880.0 - 1.0).abs() < 0.002);
        let o = render(e, &[0.5], &a);
        assert_eq!(o.len(), a.len() * 2);
        assert!((freq(&o.ch[0], sr) / 220.0 - 1.0).abs() < 0.002);
    }

    #[test]
    fn formant_shift_keeps_the_pitch() {
        let sr = 48000.0;
        let a = Audio::new(sr, vec![sine(440.0, 0.5, sr)]);
        let o = render(find("Formant Shift"), &[5.0, 100.0], &a);
        assert_eq!(o.len(), a.len());
        assert!((freq(&o.ch[0], sr) / 440.0 - 1.0).abs() < 0.005);
        // No shift: the input comes back.
        let o = render(find("Formant Shift"), &[0.0, 100.0], &a);
        let err = o.ch[0]
            .iter()
            .zip(&a.ch[0])
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-3, "{err}");
    }

    #[test]
    fn delay_echoes_at_the_time() {
        let mut x = vec![0.0f32; 2400];
        x[0] = 1.0;
        let a = Audio::new(SR, vec![x]);
        let e = find("Delay");
        let v = with(
            e,
            &[
                ("Time", 50.0),
                ("Feedback", 50.0),
                ("Tone", 100.0),
                ("Mix", 100.0),
            ],
        );
        let o = render(e, &v, &a);
        let d = (0.05 * SR) as usize;
        assert!((o.ch[0][d] - 1.0).abs() < 1e-6);
        assert!((o.ch[0][2 * d] - 0.5).abs() < 1e-6);
        assert!(o.ch[0][d - 1].abs() < 1e-9 && o.ch[0][d + 1].abs() < 1e-9);
        assert!(o.len() > a.len() && o.len() < a.len() + (MAX_TAIL_S * SR) as usize);
        // Ping-pong: the second echo is on the right.
        let v = with(
            e,
            &[
                ("Time", 50.0),
                ("Feedback", 50.0),
                ("Tone", 100.0),
                ("Mix", 100.0),
                ("Ping-pong", 1.0),
            ],
        );
        let o = render(e, &v, &a);
        assert_eq!(o.channels(), 2);
        assert!(o.ch[0][d] > 0.4 && o.ch[1][d].abs() < 1e-9);
        assert!(o.ch[1][2 * d] > 0.2 && o.ch[0][2 * d].abs() < 1e-9);
    }

    #[test]
    fn reverbs_ring_and_decay() {
        let mut x = vec![0.0f32; 1200];
        x[0] = 1.0;
        let a = Audio::new(SR, vec![x]);
        for name in [
            "Dark Reverb",
            "Reverb",
            "Tape Echo",
            "Convolution",
            "Resonator",
        ] {
            let e = find(name);
            let o = render(e, &with(e, &[("Mix", 100.0)]), &a);
            assert!(
                o.len() > a.len() + (SR * 0.3) as usize,
                "{name} {}",
                o.len()
            );
            assert!(
                o.len() < a.len() + (MAX_TAIL_S * SR) as usize,
                "{name} untrimmed"
            );
            let q = o.len() / 8;
            let e0 = rms(&[o.ch[0][..q].to_vec()]);
            let e1 = rms(&[o.ch[0][o.len() - q..].to_vec()]);
            assert!(e1 < e0 * 0.1, "{name} {e0} {e1}");
        }
        // Every type rings.
        let e = find("Reverb");
        for t in 0..4 {
            let o = render(e, &with(e, &[("Type", t as f32), ("Mix", 100.0)]), &a);
            assert!(o.len() > a.len() + (SR * 0.2) as usize);
        }
    }

    #[test]
    fn reverb_level_is_matched() {
        // Noise low-passed at 800 Hz, closer to music than white noise.
        let mut rng = Noise::new(3);
        let k = onepole(800.0, SR);
        let mut st = 0.0;
        let x: Vec<f32> = (0..(SR * 1.5) as usize)
            .map(|_| {
                st += k * (rng.next() - st);
                0.3 * st
            })
            .collect();
        let a = Audio::new(SR, vec![x]);
        let dry = rms(&a.ch[..]);
        for (name, t) in [
            ("Dark Reverb", 0),
            ("Convolution", 0),
            ("Reverb", 0),
            ("Reverb", 1),
            ("Reverb", 2),
            ("Reverb", 3),
        ] {
            let e = find(name);
            let v = match name {
                "Reverb" => with(e, &[("Mix", 100.0), ("Type", t as f32)]),
                _ => with(e, &[("Mix", 100.0)]),
            };
            let o = render(e, &v, &a);
            let wet = rms(&[o.ch[0][(SR * 0.5) as usize..a.len()].to_vec()]);
            let db = 20.0 * (wet / dry).log10();
            assert!(db.abs() < 6.0, "{name} {t} {db} dB");
        }
    }

    #[test]
    fn reverse_reverb_swells_into_the_sound() {
        let n = 4800;
        let mut x = vec![0.0f32; n];
        for (i, v) in x.iter_mut().enumerate().take(480) {
            *v = (TAU * 300.0 * i as f32 / SR).sin() * 0.5;
        }
        let a = Audio::new(SR, vec![x.clone()]);
        let e = find("Reverse Reverb");
        let o = render(e, &[1.0, 3.0, 50.0, 100.0], &a);
        let sw = SR as usize;
        assert_eq!(o.len(), n + sw);
        assert_eq!(o.channels(), 2);
        let part = |a: usize, b: usize| rms(&[o.ch[0][a..b].to_vec()]);
        assert!(
            part(sw * 3 / 4, sw) > 4.0 * part(0, sw / 4),
            "the swell rises"
        );
        assert!(part(sw * 3 / 4, sw) > 1e-3);
        // The input follows the swell.
        let o0 = render(e, &[1.0, 3.0, 50.0, 0.0], &a);
        for i in 0..n {
            assert!((o.ch[0][sw + i] - o0.ch[0][sw + i] - x[i]).abs() < 1e-5);
        }
    }

    #[test]
    fn convolution_with_a_unit_impulse_is_the_input() {
        let a = test_audio(0.5, true);
        let ir = Audio::new(SR, vec![vec![1.0]]);
        let e = find("Convolution");
        let v = with(e, &[("Mix", 100.0)]);
        let o = convolve_with(&v, &a, &Job::new(), &ir, 1.0);
        assert_eq!(o.len(), a.len());
        for c in 0..2 {
            let err = o.ch[c]
                .iter()
                .zip(&a.ch[c])
                .map(|(x, y)| (x - y).abs())
                .fold(0.0, f32::max);
            assert!(err < 1e-4, "{err}");
        }
        // A delayed, halved impulse at another rate, through set_impulse.
        let mut h = vec![0.0f32; 2 * 480];
        h[2 * 240] = 0.5;
        set_impulse(Some(Audio::new(2.0 * SR, vec![h])));
        let o = render(e, &v, &a);
        set_impulse(None);
        let d = 240;
        let err = (0..a.len())
            .map(|i| (o.ch[0][i + d] - a.ch[0][i]).abs())
            .fold(0.0, f32::max);
        assert!(err < 0.05, "{err}");
        // Long input against a long response matches direct convolution.
        let mut rng = Noise::new(5);
        let x: Vec<f32> = (0..20000).map(|_| rng.next()).collect();
        let h: Vec<f32> = (0..5000).map(|_| rng.next() * 0.01).collect();
        let y = convolve(&x, &h, &Job::new(), 0.0, 1.0).unwrap();
        for &i in &[0usize, 777, 4999, 12345, 24998] {
            let want: f32 = (0..h.len())
                .filter(|&k| k <= i && i - k < x.len())
                .map(|k| h[k] * x[i - k])
                .sum();
            assert!((y[i] - want).abs() < 1e-3, "{i}");
        }
    }

    #[test]
    fn granular_freeze_has_the_asked_length() {
        let a = test_audio(0.5, true);
        let e = find("Granular Freeze");
        for len in [0.5, 2.0] {
            let o = render(e, &with(e, &[("Length", len)]), &a);
            assert_eq!(o.len(), (len * SR) as usize);
            assert_eq!(o.channels(), 2);
            let r = rms(&o.ch);
            assert!(r > 0.05 && r < 1.0, "{r}");
        }
        // Deterministic.
        let v = with(e, &[("Spray", 80.0), ("Spread", 5.0)]);
        assert_eq!(render(e, &v, &a), render(e, &v, &a));
    }

    #[test]
    fn resonator_rings_at_the_note() {
        let sr = 48000.0;
        let mut rng = Noise::new(11);
        let x: Vec<f32> = (0..(0.02 * sr) as usize)
            .map(|_| rng.next() * 0.5)
            .collect();
        let a = Audio::new(sr, vec![x]);
        let e = find("Resonator");
        for note in [57.0, 69.0, 81.0] {
            let o = render(e, &[note, 0.0, 1.0, 50.0, 100.0], &a);
            let t = &o.ch[0][(0.1 * sr) as usize..(0.4 * sr) as usize];
            let want = 440.0 * ((note - 69.0) / 12.0).exp2();
            // The autocorrelation peak near the period.
            let p = sr / want;
            let ac = |lag: usize| t.iter().zip(&t[lag..]).map(|(a, b)| a * b).sum::<f32>();
            let lo = (p * 0.9) as usize;
            let hi = (p * 1.1) as usize + 1;
            let best = (lo..=hi).max_by(|&a, &b| ac(a).total_cmp(&ac(b))).unwrap();
            let (y0, y1, y2) = (ac(best - 1), ac(best), ac(best + 1));
            let lag = best as f32 + 0.5 * (y0 - y2) / (y0 - 2.0 * y1 + y2);
            let f = sr / lag;
            assert!((f / want - 1.0).abs() < 0.01, "{note}: {f} vs {want}");
        }
    }

    #[test]
    fn modulation_changes_the_sound() {
        let a = test_audio(0.3, false);
        for name in ["Chorus", "Flanger", "Phaser", "Comb", "Granular Smear"] {
            let e = find(name);
            let o = render(e, &defaults(e), &a);
            let diff = o.ch[0]
                .iter()
                .zip(&a.ch[0])
                .map(|(x, y)| (x - y).abs())
                .fold(0.0, f32::max);
            assert!(diff > 0.01, "{name}");
            let o0 = render(e, &with(e, &[("Mix", 0.0)]), &a);
            assert_eq!(o0.ch[0], a.ch[0], "{name} dry");
        }
        // The chorus makes mono wide.
        let o = render(find("Chorus"), &defaults(find("Chorus")), &a);
        assert_eq!(o.channels(), 2);
        assert!(o.ch[0] != o.ch[1]);
    }
}

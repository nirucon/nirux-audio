//! The tone effects printed into a sample: EQ and filters, dynamics,
//! colour (drive, tape, lo-fi, bitcrush), modulation (ring mod, tremolo),
//! the volume envelope, pan and width, stutter, and two finishing tools
//! (sub bass, exciter).
//!
//! Every render runs offline over the whole input, so look-ahead costs no
//! latency and the output stays aligned with the input. Filters start
//! settled on the first sample (no step at the start), envelope followers
//! start at the first sample's level, noise uses fixed seeds, and each
//! render runs with denormals flushed. Code condensed from other plugins
//! names its source where it is used.
// Frame loops walk several channel arrays by index.
#![allow(clippy::needless_range_loop)]
use super::{Effect, Knob};
use crate::audio::{Audio, Job};
use niruaudio::dsp::oversample::Oversampler;
use niruaudio::dsp::{db_to_gain, time_coef, DenormalGuard, Noise};
use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

pub static EFFECTS: &[Effect] = &[
    Effect {
        name: "EQ",
        group: "Filter",
        help: "Low shelf, mid peak and an 8 kHz high shelf",
        knobs: EQ_K,
        tail: false,
        render: eq,
    },
    Effect {
        name: "Filter",
        group: "Filter",
        help: "Resonant high, low, band-pass or notch filter",
        knobs: FILTER_K,
        tail: false,
        render: filter,
    },
    Effect {
        name: "Tilt EQ",
        group: "Filter",
        help: "Tilts the spectrum dark or bright around a pivot",
        knobs: TILT_K,
        tail: false,
        render: tilt,
    },
    Effect {
        name: "Compressor",
        group: "Dynamics",
        help: "Stereo-linked compressor, RMS and peak detector",
        knobs: COMP_K,
        tail: false,
        render: compressor,
    },
    Effect {
        name: "Limiter",
        group: "Dynamics",
        help: "Look-ahead limiter, never passes the ceiling",
        knobs: LIMIT_K,
        tail: false,
        render: limiter,
    },
    Effect {
        name: "Gate",
        group: "Dynamics",
        help: "Look-ahead noise gate with hold",
        knobs: GATE_K,
        tail: false,
        render: gate,
    },
    Effect {
        name: "Transient",
        group: "Dynamics",
        help: "Boosts or softens attacks and sustain",
        knobs: TRANS_K,
        tail: false,
        render: transient,
    },
    Effect {
        name: "Drive",
        group: "Colour",
        help: "Oversampled saturation, five curves",
        knobs: DRIVE_K,
        tail: false,
        render: drive,
    },
    Effect {
        name: "Tape",
        group: "Colour",
        help: "Tape saturation, wear, wow, flutter and hiss",
        knobs: TAPE_K,
        tail: false,
        render: tape,
    },
    Effect {
        name: "Exciter",
        group: "Colour",
        help: "Adds harmonics above a frequency",
        knobs: EXCITE_K,
        tail: false,
        render: exciter,
    },
    Effect {
        name: "Sub Bass",
        group: "Colour",
        help: "Adds a sub an octave below the bass",
        knobs: SUB_K,
        tail: false,
        render: sub_bass,
    },
    Effect {
        name: "Lo-Fi",
        group: "Lo-Fi",
        help: "Old media: sampler, radio, phone, vinyl, cassette",
        knobs: LOFI_K,
        tail: false,
        render: lofi,
    },
    Effect {
        name: "Bitcrush",
        group: "Lo-Fi",
        help: "Fewer bits and a lower sample rate",
        knobs: CRUSH_K,
        tail: false,
        render: bitcrush,
    },
    Effect {
        name: "Ring Mod",
        group: "Modulation",
        help: "Multiplies with a carrier: sum and difference",
        knobs: RING_K,
        tail: false,
        render: ring_mod,
    },
    Effect {
        name: "Tremolo",
        group: "Modulation",
        help: "Volume modulation, optionally across the stereo field",
        knobs: TREM_K,
        tail: false,
        render: tremolo,
    },
    Effect {
        name: "Volume Envelope",
        group: "Shape",
        help: "An AHDSR over the whole length (times in %)",
        knobs: VENV_K,
        tail: false,
        render: volume_envelope,
    },
    Effect {
        name: "Pan & Width",
        group: "Stereo",
        help: "Pan, width, Haas delay and rotation",
        knobs: PAN_K,
        tail: false,
        render: pan_width,
    },
    Effect {
        name: "Stutter",
        group: "Texture",
        help: "Repeats the first slice, length kept",
        knobs: STUT_K,
        tail: false,
        render: stutter,
    },
];

// ------------------------------------------------------------ knobs

const EQ_K: &[Knob] = &[
    Knob::new("Low", -18.0, 18.0, 0.0, "dB"),
    Knob::new("Low freq", 20.0, 1000.0, 120.0, "Hz").log(),
    Knob::new("Mid", -18.0, 18.0, 0.0, "dB"),
    Knob::new("Mid freq", 100.0, 12000.0, 1000.0, "Hz").log(),
    Knob::new("Mid Q", 0.2, 10.0, 1.0, "").log(),
    Knob::new("High", -18.0, 18.0, 0.0, "dB"),
];

const FILTER_K: &[Knob] = &[
    Knob::choice("Type", &["High-pass", "Low-pass", "Band-pass", "Notch"], 1),
    Knob::new("Freq", 20.0, 20000.0, 2000.0, "Hz").log(),
    Knob::new("Reso", 0.0, 100.0, 0.0, "%"),
    Knob::choice("Slope", &["12 dB", "24 dB", "48 dB"], 1),
];

const TILT_K: &[Knob] = &[
    Knob::new("Tilt", -12.0, 12.0, 0.0, "dB"),
    Knob::new("Pivot", 100.0, 5000.0, 800.0, "Hz").log(),
];

const COMP_K: &[Knob] = &[
    Knob::new("Threshold", -60.0, 0.0, -18.0, "dB"),
    Knob::new("Ratio", 1.0, 20.0, 4.0, "").log(),
    Knob::new("Attack", 0.1, 100.0, 10.0, "ms").log(),
    Knob::new("Release", 10.0, 2000.0, 150.0, "ms").log(),
    Knob::new("Knee", 0.0, 24.0, 6.0, "dB"),
    Knob::new("Makeup", -12.0, 24.0, 0.0, "dB"),
];

const LIMIT_K: &[Knob] = &[
    Knob::new("Input", 0.0, 24.0, 0.0, "dB"),
    Knob::new("Ceiling", -24.0, 0.0, -0.3, "dB"),
    Knob::new("Release", 1.0, 1000.0, 60.0, "ms").log(),
];

const GATE_K: &[Knob] = &[
    Knob::new("Threshold", -80.0, 0.0, -40.0, "dB"),
    Knob::new("Range", 0.0, 100.0, 100.0, "dB"),
    Knob::new("Attack", 0.1, 50.0, 1.0, "ms").log(),
    Knob::new("Hold", 0.0, 500.0, 30.0, "ms"),
    Knob::new("Release", 5.0, 2000.0, 120.0, "ms").log(),
];

const TRANS_K: &[Knob] = &[
    Knob::new("Attack", -100.0, 100.0, 0.0, "%"),
    Knob::new("Sustain", -100.0, 100.0, 0.0, "%"),
];

const DRIVE_K: &[Knob] = &[
    Knob::choice(
        "Type",
        &["Warm tape", "Tube", "Fuzz", "Hard clip", "Fold"],
        0,
    ),
    Knob::new("Drive", 0.0, 48.0, 12.0, "dB"),
    Knob::new("Tone", -100.0, 100.0, 0.0, "%"),
    Knob::new("Mix", 0.0, 100.0, 100.0, "%"),
    Knob::new("Output", -24.0, 12.0, 0.0, "dB"),
];

const TAPE_K: &[Knob] = &[
    Knob::new("Saturation", 0.0, 100.0, 30.0, "%"),
    Knob::new("Age", 0.0, 100.0, 20.0, "%"),
    Knob::new("Wow", 0.0, 100.0, 15.0, "%"),
    Knob::new("Flutter", 0.0, 100.0, 10.0, "%"),
    Knob::new("Hiss", 0.0, 100.0, 0.0, "%"),
];

const EXCITE_K: &[Knob] = &[
    Knob::new("Freq", 1000.0, 12000.0, 3500.0, "Hz").log(),
    Knob::new("Drive", 0.0, 100.0, 50.0, "%"),
    Knob::new("Amount", 0.0, 100.0, 30.0, "%"),
];

const SUB_K: &[Knob] = &[
    Knob::new("Level", -24.0, 12.0, -6.0, "dB"),
    Knob::new("Track", 60.0, 400.0, 160.0, "Hz").log(),
    Knob::new("Tone", 40.0, 300.0, 110.0, "Hz").log(),
    Knob::new("Dry", 0.0, 100.0, 100.0, "%"),
];

const LOFI_K: &[Knob] = &[
    Knob::choice(
        "Mode",
        &["Sampler", "Radio", "Phone", "Vinyl", "Cassette"],
        0,
    ),
    Knob::new("Amount", 0.0, 100.0, 50.0, "%"),
    Knob::new("Noise", 0.0, 100.0, 20.0, "%"),
    Knob::new("Mix", 0.0, 100.0, 100.0, "%"),
];

const CRUSH_K: &[Knob] = &[
    Knob::new("Bits", 1.0, 16.0, 8.0, ""),
    Knob::new("Rate", 100.0, 48000.0, 11025.0, "Hz").log(),
    Knob::new("Jitter", 0.0, 100.0, 0.0, "%"),
    Knob::new("Mix", 0.0, 100.0, 100.0, "%"),
];

const RING_K: &[Knob] = &[
    Knob::new("Freq", 1.0, 5000.0, 180.0, "Hz").log(),
    Knob::choice("Shape", &["Sine", "Square", "Triangle"], 0),
    Knob::new("Drift", 0.0, 100.0, 0.0, "%"),
    Knob::new("Mix", 0.0, 100.0, 100.0, "%"),
];

const TREM_K: &[Knob] = &[
    Knob::new("Rate", 0.1, 30.0, 4.0, "Hz").log(),
    Knob::new("Depth", 0.0, 100.0, 50.0, "%"),
    Knob::choice("Shape", &["Sine", "Triangle", "Square"], 0),
    Knob::new("Stereo", 0.0, 100.0, 0.0, "%"),
];

const VENV_K: &[Knob] = &[
    Knob::new("Attack", 0.0, 100.0, 2.0, "%"),
    Knob::new("Hold", 0.0, 100.0, 10.0, "%"),
    Knob::new("Decay", 0.0, 100.0, 40.0, "%"),
    Knob::new("Sustain", 0.0, 100.0, 30.0, "%"),
    Knob::new("Release", 0.0, 100.0, 20.0, "%"),
    Knob::new("Curve", -100.0, 100.0, 30.0, "%"),
];

const PAN_K: &[Knob] = &[
    Knob::new("Pan", -100.0, 100.0, 0.0, "%"),
    Knob::new("Width", 0.0, 200.0, 100.0, "%"),
    Knob::new("Haas", -30.0, 30.0, 0.0, "ms"),
    Knob::new("Rotate", -90.0, 90.0, 0.0, ""),
];

const STUT_K: &[Knob] = &[
    Knob::new("Slice", 10.0, 2000.0, 125.0, "ms").log(),
    Knob::new("Repeats", 1.0, 64.0, 8.0, ""),
    Knob::new("Decay", 0.0, 12.0, 1.5, "dB"),
    Knob::new("Pitch", -12.0, 12.0, 0.0, "st"),
    Knob::new("Gate", 5.0, 100.0, 100.0, "%"),
    Knob::choice("Reverse", &["Off", "Every other"], 0),
];

// ------------------------------------------------------------ helpers

/// The knob values, clamped to their ranges (a missing or non-finite value
/// takes the default; selectors are rounded to an index).
fn vals(values: &[f32], knobs: &[Knob]) -> Vec<f32> {
    knobs
        .iter()
        .enumerate()
        .map(|(i, k)| {
            let v = values
                .get(i)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(k.default)
                .clamp(k.min, k.max);
            if k.choices.is_empty() {
                v
            } else {
                v.round()
            }
        })
        .collect()
}

/// Progress is reported and the cancel flag read every `BLOCK` frames.
const BLOCK: usize = 4096;

struct Prog<'a> {
    job: &'a Job,
    inv: f32,
}

impl<'a> Prog<'a> {
    fn new(job: &'a Job, total: usize) -> Self {
        Prog {
            job,
            inv: 1.0 / total.max(1) as f32,
        }
    }

    /// True when the job was cancelled (checked every block).
    #[inline]
    fn stop(&self, done: usize) -> bool {
        if done & (BLOCK - 1) == 0 {
            self.job.set(done as f32 * self.inv);
            self.job.cancelled()
        } else {
            false
        }
    }
}

fn finish(job: &Job, ch: Vec<Vec<f32>>, rate: f32) -> Audio {
    job.set(1.0);
    Audio { rate, ch }
}

/// A soft clipper with slope 1 at zero, limited to +-1 (from NIRUTAPE,
/// via plugins/nirusample/src/dsp.rs).
#[inline]
fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// NIRUTAPE's "Warm" curve: round, a little asymmetric, slope 1 at zero
/// (from plugins/nirusample/src/fx.rs).
#[inline]
fn tape_curve(x: f32) -> f32 {
    const ASYM: f32 = 0.11;
    let c = |v: f32| soft(v * 1.25) * 0.8;
    c(x + ASYM) - c(ASYM)
}

/// The cubic diode clipper 1.5 x - 0.5 x^3, flat at +-1 (from NIRUDIST).
#[inline]
fn clip3(x: f32) -> f32 {
    let x = x.clamp(-1.0, 1.0);
    1.5 * x - 0.5 * x * x * x
}

/// A triangle wave folder: linear up to +-1, then folds back (from NIRUDIST).
#[inline]
fn fold(x: f32) -> f32 {
    let w = (x + 1.0) * 0.25;
    let w = (w - w.floor()) * 4.0;
    if w <= 2.0 {
        w - 1.0
    } else {
        3.0 - w
    }
}

/// Linear interpolation into `x` at position `p` (clamped to the ends).
#[inline]
fn lerp_at(x: &[f32], p: f64) -> f32 {
    let last = x.len().saturating_sub(1);
    let p = p.clamp(0.0, last as f64);
    let i = p as usize;
    let f = (p - i as f64) as f32;
    let a = x[i];
    let b = x[(i + 1).min(last)];
    a + (b - a) * f
}

/// One step of an envelope follower.
#[inline]
fn follow(env: &mut f32, x: f32, att: f32, rel: f32) {
    let k = if x > *env { att } else { rel };
    *env += (x - *env) * k;
}

/// The largest absolute sample of frame `i` over the channels.
#[inline]
fn frame_peak(ch: &[Vec<f32>], i: usize) -> f32 {
    ch.iter().fold(0.0f32, |m, c| m.max(c[i].abs()))
}

/// The largest absolute sample over the channels in frames `i - w ..= i`.
fn running_max(ch: &[Vec<f32>], w: usize) -> Vec<f32> {
    let n = ch.first().map_or(0, Vec::len);
    let peak: Vec<f32> = (0..n).map(|i| frame_peak(ch, i)).collect();
    let mut out = Vec::with_capacity(n);
    let mut dq = std::collections::VecDeque::with_capacity(w + 2);
    for i in 0..n {
        while dq.back().is_some_and(|&b: &usize| peak[b] <= peak[i]) {
            dq.pop_back();
        }
        dq.push_back(i);
        while dq.front().is_some_and(|&f| f + w < i) {
            dq.pop_front();
        }
        out.push(peak[dq[0]]);
    }
    out
}

/// A noise source in -1..1 and 0..1.
struct Rng(Noise);

impl Rng {
    fn new(seed: u32) -> Self {
        Rng(Noise::new(seed))
    }
    #[inline]
    fn bi(&mut self) -> f32 {
        self.0.next()
    }
    #[inline]
    fn unit(&mut self) -> f32 {
        0.5 + 0.5 * self.0.next()
    }
}

/// A slow smooth random value in -1..1: a new target every `period`
/// samples, followed by a one-pole (from plugins/nirusample/src/fx.rs).
#[derive(Clone, Copy, Debug, Default)]
struct Wander {
    v: f32,
    target: f32,
    count: u32,
}

impl Wander {
    #[inline]
    fn tick(&mut self, rng: &mut Rng, period: u32, a: f32) -> f32 {
        if self.count == 0 {
            self.target = rng.bi();
            self.count = period.max(1);
        }
        self.count -= 1;
        self.v += (self.target - self.v) * a;
        self.v
    }
}

// ------------------------------------------------------------ biquads

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Lp,
    Hp,
    Bp,
    Notch,
    Peak,
    LowShelf,
    HighShelf,
}

/// A transposed direct form II biquad (RBJ cookbook), like the kit's
/// `Biquad` plus band-pass, notch and a settle to a DC value.
#[derive(Clone, Copy, Debug, Default)]
struct Bq {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    /// The gain at DC.
    g0: f32,
    z1: f32,
    z2: f32,
}

impl Bq {
    fn new(kind: Kind, sr: f32, freq: f32, q: f32, db: f32) -> Bq {
        let sr = sr as f64;
        let f = (freq as f64).clamp(5.0, sr * 0.49);
        let w = std::f64::consts::TAU * f / sr;
        let (s, c) = w.sin_cos();
        let al = s / (2.0 * (q as f64).max(0.05));
        let a = 10f64.powf(db as f64 / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            Kind::Lp => (
                (1.0 - c) / 2.0,
                1.0 - c,
                (1.0 - c) / 2.0,
                1.0 + al,
                -2.0 * c,
                1.0 - al,
            ),
            Kind::Hp => (
                (1.0 + c) / 2.0,
                -(1.0 + c),
                (1.0 + c) / 2.0,
                1.0 + al,
                -2.0 * c,
                1.0 - al,
            ),
            Kind::Bp => (al, 0.0, -al, 1.0 + al, -2.0 * c, 1.0 - al),
            Kind::Notch => (1.0, -2.0 * c, 1.0, 1.0 + al, -2.0 * c, 1.0 - al),
            Kind::Peak => (
                1.0 + al * a,
                -2.0 * c,
                1.0 - al * a,
                1.0 + al / a,
                -2.0 * c,
                1.0 - al / a,
            ),
            Kind::LowShelf => {
                let sq = 2.0 * a.sqrt() * al;
                (
                    a * ((a + 1.0) - (a - 1.0) * c + sq),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                    a * ((a + 1.0) - (a - 1.0) * c - sq),
                    (a + 1.0) + (a - 1.0) * c + sq,
                    -2.0 * ((a - 1.0) + (a + 1.0) * c),
                    (a + 1.0) + (a - 1.0) * c - sq,
                )
            }
            Kind::HighShelf => {
                let sq = 2.0 * a.sqrt() * al;
                (
                    a * ((a + 1.0) + (a - 1.0) * c + sq),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
                    a * ((a + 1.0) + (a - 1.0) * c - sq),
                    (a + 1.0) - (a - 1.0) * c + sq,
                    2.0 * ((a - 1.0) - (a + 1.0) * c),
                    (a + 1.0) - (a - 1.0) * c - sq,
                )
            }
        };
        let g0 = match kind {
            Kind::Hp | Kind::Bp => 0.0,
            Kind::Lp | Kind::Notch | Kind::Peak | Kind::HighShelf => 1.0,
            Kind::LowShelf => a * a,
        };
        Bq {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
            g0: g0 as f32,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Set the state as if `x` had been the input forever; returns the
    /// output for it.
    fn settle(&mut self, x: f32) -> f32 {
        let y = self.g0 * x;
        self.z2 = self.b2 * x - self.a2 * y;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        y
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Biquads in series.
#[derive(Clone, Debug, Default)]
struct Chain(Vec<Bq>);

impl Chain {
    fn settle(&mut self, x: f32) -> f32 {
        self.0.iter_mut().fold(x, |v, b| b.settle(v))
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        self.0.iter_mut().fold(x, |v, b| b.tick(v))
    }
}

/// Run every channel through a copy of `chain`, settled on its first
/// sample.
fn run_chain(a: &Audio, job: &Job, chain: &Chain) -> Audio {
    let _dn = DenormalGuard::new();
    let n = a.len();
    let prog = Prog::new(job, n * a.channels());
    let mut out = Vec::with_capacity(a.channels());
    for (c, x) in a.ch.iter().enumerate() {
        let mut f = chain.clone();
        f.settle(x.first().copied().unwrap_or(0.0));
        let mut y = Vec::with_capacity(n);
        for (i, &s) in x.iter().enumerate() {
            if prog.stop(c * n + i) {
                return a.clone();
            }
            y.push(f.tick(s));
        }
        out.push(y);
    }
    finish(job, out, a.rate)
}

// ------------------------------------------------------------ filters

/// The fixed frequency of the EQ's high shelf.
const EQ_HIGH_HZ: f32 = 8000.0;

fn eq(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, EQ_K);
    let sr = a.rate;
    let mut c = Chain::default();
    if k[0].abs() > 1e-3 {
        c.0.push(Bq::new(Kind::LowShelf, sr, k[1], 0.707, k[0]));
    }
    if k[2].abs() > 1e-3 {
        c.0.push(Bq::new(Kind::Peak, sr, k[3], k[4], k[2]));
    }
    if k[5].abs() > 1e-3 {
        c.0.push(Bq::new(Kind::HighShelf, sr, EQ_HIGH_HZ, 0.707, k[5]));
    }
    run_chain(a, job, &c)
}

/// Butterworth section Qs for 2nd, 4th and 8th order (the last is the
/// highest, where the resonance goes).
const BUTTER_Q: [&[f32]; 3] = [
    &[FRAC_1_SQRT_2],
    &[0.5412, 1.3066],
    &[0.5098, 0.6013, 0.9000, 2.5629],
];

/// The highest Q the resonance reaches.
const MAX_RESO_Q: f32 = 14.0;

fn filter_chain(k: &[f32], sr: f32) -> Chain {
    let ty = k[0] as usize;
    let freq = k[1];
    let r = (k[2] * 0.01).powi(2);
    let qs = BUTTER_Q[(k[3] as usize).min(2)];
    let mut c = Chain::default();
    for (s, &qb) in qs.iter().enumerate() {
        let (kind, q) = match ty {
            0 | 1 => {
                let kind = if ty == 0 { Kind::Hp } else { Kind::Lp };
                let q = if s + 1 == qs.len() {
                    qb + (MAX_RESO_Q - qb) * r
                } else {
                    qb
                };
                (kind, q)
            }
            2 => (Kind::Bp, 0.7 + 11.3 * r),
            _ => (Kind::Notch, 0.7 + 11.3 * r),
        };
        c.0.push(Bq::new(kind, sr, freq, q, 0.0));
    }
    c
}

fn filter(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, FILTER_K);
    run_chain(a, job, &filter_chain(&k, a.rate))
}

fn tilt(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, TILT_K);
    let half = 0.5 * k[0];
    let mut c = Chain::default();
    if half.abs() > 1e-3 {
        c.0.push(Bq::new(Kind::LowShelf, a.rate, k[1], 0.5, -half));
        c.0.push(Bq::new(Kind::HighShelf, a.rate, k[1], 0.5, half));
    }
    run_chain(a, job, &c)
}

// ------------------------------------------------------------ dynamics

/// The compressor's static curve: the gain change in dB (<= 0) for a level.
#[inline]
fn comp_curve(level_db: f32, thr: f32, ratio: f32, knee: f32) -> f32 {
    let slope = 1.0 - 1.0 / ratio;
    let over = level_db - thr;
    if knee > 0.0 && 2.0 * over.abs() <= knee {
        let t = over + 0.5 * knee;
        -slope * t * t / (2.0 * knee)
    } else if over > 0.0 {
        -slope * over
    } else {
        0.0
    }
}

/// Feed-forward and stereo-linked. The detector is the mean in dB of a
/// peak follower (30 ms release) and a 10 ms RMS; attack and release
/// smooth the gain change.
fn compressor(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, COMP_K);
    let (thr, ratio, knee, makeup) = (k[0], k[1], k[4], k[5]);
    let _dn = DenormalGuard::new();
    let sr = a.rate;
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let rms_a = time_coef(sr, 10.0);
    let pk_rel = time_coef(sr, 30.0);
    let att = time_coef(sr, k[2]);
    let rel = time_coef(sr, k[3]);
    let level = |pk: f32, ms: f32| {
        // 0.5 * (20 log10 pk + 10 log10 ms), floored at -200 dB.
        5.0 * (pk.max(1e-10).log10() * 2.0 + ms.max(1e-20).log10())
    };
    let mut pk = frame_peak(&a.ch, 0);
    let mut ms = pk * pk;
    let mut g = comp_curve(level(pk, ms), thr, ratio, knee);
    let prog = Prog::new(job, n);
    let mut out = vec![vec![0.0f32; n]; a.channels()];
    for i in 0..n {
        if prog.stop(i) {
            return a.clone();
        }
        let p = frame_peak(&a.ch, i);
        ms += rms_a * (p * p - ms);
        if p > pk {
            pk = p;
        } else {
            pk += pk_rel * (p - pk);
        }
        let target = comp_curve(level(pk, ms), thr, ratio, knee);
        g += (target - g) * if target < g { att } else { rel };
        let gain = db_to_gain(g + makeup);
        for (o, x) in out.iter_mut().zip(&a.ch) {
            o[i] = x[i] * gain;
        }
    }
    finish(job, out, sr)
}

/// The limiter's look-ahead (ms).
const LIMIT_LOOKAHEAD_MS: f32 = 2.0;

/// Offline look-ahead limiting, stereo-linked. The needed gain per frame
/// is turned into a running minimum over the look-ahead window, averaged
/// over the same window (a smooth attack that is still below the needed
/// gain everywhere) and released with a one-pole. A final clamp catches
/// rounding, so no sample passes the ceiling.
fn limiter(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, LIMIT_K);
    let _dn = DenormalGuard::new();
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let gin = db_to_gain(k[0]);
    let ceil = db_to_gain(k[1]);
    let rel = time_coef(a.rate, k[2]);
    let la = ((LIMIT_LOOKAHEAD_MS * 0.001 * a.rate) as usize).max(1);
    let prog = Prog::new(job, 4 * n);
    // Needed gain.
    let mut need = Vec::with_capacity(n);
    for i in 0..n {
        if prog.stop(i) {
            return a.clone();
        }
        let p = frame_peak(&a.ch, i) * gin;
        need.push(if p > ceil { ceil / p } else { 1.0 });
    }
    // Running minimum over [i, i + la], walked from the end.
    let mut hmin = vec![1.0f32; n];
    let mut dq = std::collections::VecDeque::with_capacity(la + 2);
    for i in (0..n).rev() {
        if prog.stop(n + (n - 1 - i)) {
            return a.clone();
        }
        while dq.back().is_some_and(|&b: &usize| need[b] >= need[i]) {
            dq.pop_back();
        }
        dq.push_back(i);
        while dq.front().is_some_and(|&f| f > i + la) {
            dq.pop_front();
        }
        hmin[i] = need[dq[0]];
    }
    // Mean over [i - la, i], then the release.
    let mut sum = 0.0f64;
    let mut g = 1.0f32;
    let mut out = vec![vec![0.0f32; n]; a.channels()];
    for i in 0..n {
        if prog.stop(2 * n + i) {
            return a.clone();
        }
        sum += hmin[i] as f64;
        if i > la {
            sum -= hmin[i - la - 1] as f64;
        }
        let avg = (sum / (i.min(la) + 1) as f64) as f32;
        if i == 0 || avg < g {
            g = avg;
        } else {
            g += (avg - g) * rel;
            g = g.min(avg);
        }
        for (o, x) in out.iter_mut().zip(&a.ch) {
            o[i] = (x[i] * gin * g).clamp(-ceil, ceil);
        }
    }
    finish(job, out, a.rate)
}

/// The gate closes this far below the threshold (hysteresis, dB).
const GATE_HYST_DB: f32 = 3.0;

/// A stereo-linked gate. The detector looks ahead by the attack time, so
/// the gate is open when a hit arrives. Range is the attenuation when
/// closed; at the top of its range the gate closes fully.
fn gate(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, GATE_K);
    let _dn = DenormalGuard::new();
    let sr = a.rate;
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let open_lvl = db_to_gain(k[0]);
    let close_lvl = db_to_gain(k[0] - GATE_HYST_DB);
    let floor = if k[1] >= 99.9 { 0.0 } else { db_to_gain(-k[1]) };
    let la = (k[2] * 0.001 * sr) as usize;
    let att = 1.0 / (k[2] * 0.001 * sr).max(1.0);
    let rel = 1.0 / (k[4] * 0.001 * sr).max(1.0);
    let hold = (k[3] * 0.001 * sr) as usize;
    let env_rel = time_coef(sr, 10.0);
    let mut env = frame_peak(&a.ch, la.min(n - 1));
    let mut open = env > open_lvl;
    // The opening 0..1, ramped linearly; the gain bends it (squared).
    let mut s = if open { 1.0f32 } else { 0.0 };
    let mut held = 0usize;
    let prog = Prog::new(job, n);
    let mut out = vec![vec![0.0f32; n]; a.channels()];
    for i in 0..n {
        if prog.stop(i) {
            return a.clone();
        }
        let p = if i + la < n {
            frame_peak(&a.ch, i + la)
        } else {
            0.0
        };
        follow(&mut env, p, 1.0, env_rel);
        if env > open_lvl {
            open = true;
            held = hold;
        } else if env < close_lvl {
            if held > 0 {
                held -= 1;
            } else {
                open = false;
            }
        }
        s = if open {
            (s + att).min(1.0)
        } else {
            (s - rel).max(0.0)
        };
        let g = floor + (1.0 - floor) * s * s;
        for (o, x) in out.iter_mut().zip(&a.ch) {
            o[i] = x[i] * g;
        }
    }
    finish(job, out, sr)
}

/// An envelope-difference transient shaper (stereo-linked): a fast and a
/// slow attack follower give the attack, a slow and a fast release
/// follower give the sustain. +-100 % is up to about +-24 dB.
fn transient(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, TRANS_K);
    let (amt_a, amt_s) = (k[0] * 0.01, k[1] * 0.01);
    let _dn = DenormalGuard::new();
    let sr = a.rate;
    let n = a.len();
    if n == 0 || (amt_a == 0.0 && amt_s == 0.0) || job.cancelled() {
        if job.cancelled() {
            return a.clone();
        }
        return finish(job, a.ch.clone(), a.rate);
    }
    let fast = time_coef(sr, 0.5);
    let slow = time_coef(sr, 20.0);
    let mid = time_coef(sr, 40.0);
    let long = time_coef(sr, 300.0);
    let sm = time_coef(sr, 1.0);
    // A 10 ms running peak keeps a steady tone's envelope flat, so the
    // followers agree on it and only level changes move the gain.
    let det = running_max(&a.ch, (0.01 * sr) as usize);
    let e0 = det[0];
    let (mut fa, mut sa, mut fr, mut sr_e) = (e0, e0, e0, e0);
    let mut lg = 0.0f32;
    const EPS: f32 = 1e-5;
    // 1.5 x the log ratio, at most +-24 dB (ln units).
    const LIM: f32 = 2.763;
    let prog = Prog::new(job, n);
    let mut out = vec![vec![0.0f32; n]; a.channels()];
    for i in 0..n {
        if prog.stop(i) {
            return a.clone();
        }
        let p = det[i];
        follow(&mut fa, p, fast, mid);
        follow(&mut sa, p, slow, mid);
        follow(&mut fr, p, fast, mid);
        follow(&mut sr_e, p, fast, long);
        let d = amt_a * ((fa + EPS) / (sa + EPS)).ln() + amt_s * ((sr_e + EPS) / (fr + EPS)).ln();
        lg += ((1.5 * d).clamp(-LIM, LIM) - lg) * sm;
        let gain = lg.exp();
        for (o, x) in out.iter_mut().zip(&a.ch) {
            o[i] = x[i] * gain;
        }
    }
    finish(job, out, a.rate)
}

// ------------------------------------------------------------ colour

#[inline]
fn drive_curve(ty: usize, x: f32) -> f32 {
    match ty {
        0 => tape_curve(x),
        // Tube: the negative half clips earlier (even harmonics).
        1 => {
            let t = x * (2.0 / 3.0);
            if t >= 0.0 {
                clip3(t)
            } else {
                0.7 * clip3(t / 0.7)
            }
        }
        // Fuzz: high gain into a biased soft clip.
        2 => (soft(3.0 * x + 0.25) - soft(0.25)) * (1.0 / 1.2),
        3 => x.clamp(-1.0, 1.0),
        _ => fold(x),
    }
}

/// Drive at 4x oversampling. The dry signal goes through an identical
/// oversampler, so the mix has no phase comb. A 10 Hz DC blocker follows
/// the asymmetric curves, then a tilt (Tone) around 900 Hz. The wet level
/// is compensated by drive^-0.6.
fn drive(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, DRIVE_K);
    let ty = k[0] as usize;
    let pre = db_to_gain(k[1]);
    let post = pre.powf(-0.6);
    let tone_db = k[2] * 0.06;
    let mix = k[3] * 0.01;
    let out_g = db_to_gain(k[4]);
    let _dn = DenormalGuard::new();
    let sr = a.rate;
    let n = a.len();
    let dc_a = 1.0 - (-TAU * 10.0 / sr).exp();
    let prog = Prog::new(job, n * a.channels());
    let mut out = Vec::with_capacity(a.channels());
    for (c, x) in a.ch.iter().enumerate() {
        let mut os_w = Oversampler::new();
        let mut os_d = Oversampler::new();
        os_w.set_factor(4);
        os_d.set_factor(4);
        let mut tone = Chain(vec![
            Bq::new(Kind::LowShelf, sr, 900.0, 0.5, -tone_db),
            Bq::new(Kind::HighShelf, sr, 900.0, 0.5, tone_db),
        ]);
        let x0 = x.first().copied().unwrap_or(0.0);
        tone.settle(drive_curve(ty, x0 * pre));
        let mut dc = 0.0f32;
        let mut y = Vec::with_capacity(n);
        for (i, &s) in x.iter().enumerate() {
            if prog.stop(c * n + i) {
                return a.clone();
            }
            let w = os_w.process(s * pre, |u| drive_curve(ty, u));
            dc += dc_a * (w - dc);
            let w = tone.tick(w - dc) * post;
            let d = if mix < 1.0 {
                os_d.process(s, |u| u)
            } else {
                0.0
            };
            y.push((d + (w - d) * mix) * out_g);
        }
        out.push(y);
    }
    finish(job, out, sr)
}

/// Positions read through a moving delay for wow and flutter (offline:
/// the read position swings around the frame, so nothing is delayed).
struct Wobble {
    /// Wow: rate (Hz) and depth (s).
    wow: (f32, f32),
    flutter: (f32, f32),
    /// How much of the wow is random rather than periodic.
    random: f32,
    seed: u32,
}

impl Wobble {
    fn on(&self) -> bool {
        self.wow.1 > 0.0 || self.flutter.1 > 0.0
    }

    /// The input read at the wobbling positions; None when cancelled.
    fn apply(&self, src: &[Vec<f32>], sr: f32, prog: &Prog) -> Option<Vec<Vec<f32>>> {
        let n = src.first().map_or(0, Vec::len);
        let mut rng = Rng::new(self.seed);
        let mut wander = Wander::default();
        let (mut ph, mut phf, mut phf2) = (0.0f32, 0.0f32, 0.0f32);
        let wander_a = 1.0 / (0.25 * sr);
        let period = (0.9 * sr) as u32;
        let mut out = vec![Vec::with_capacity(n); src.len()];
        for i in 0..n {
            if prog.stop(i) {
                return None;
            }
            ph = (ph + self.wow.0 / sr).fract();
            phf = (phf + self.flutter.0 / sr).fract();
            phf2 = (phf2 + 1.73 * self.flutter.0 / sr).fract();
            let w = wander.tick(&mut rng, period, wander_a);
            let wow = (1.0 - self.random) * (TAU * ph).sin() + self.random * w;
            let flut = (TAU * phf).sin() + 0.3 * (TAU * phf2).sin();
            let m = (self.wow.1 * wow + self.flutter.1 * flut) * sr;
            let p = i as f64 - m as f64;
            for (o, s) in out.iter_mut().zip(src) {
                o.push(lerp_at(s, p));
            }
        }
        Some(out)
    }
}

/// Tape, condensed from plugins/nirusample/src/fx.rs (NIRUTAPE's warm
/// curve at 2x, its wear model and its wow), with flutter and a hiss bed.
/// Age's hiss and crackle follow the signal; the Hiss knob adds a steady
/// bed (the only thing that sounds on silence).
fn tape(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, TAPE_K);
    let (sat, age, wow, flut, hiss) = (
        k[0] * 0.01,
        k[1] * 0.01,
        k[2] * 0.01,
        k[3] * 0.01,
        k[4] * 0.01,
    );
    let _dn = DenormalGuard::new();
    let sr = a.rate;
    let n = a.len();
    let nch = a.channels();
    if n == 0 {
        return a.clone();
    }
    let prog = Prog::new(job, 3 * n);
    // ---- wow and flutter (about 11 cents of wow, 9 of flutter at full)
    let wob = Wobble {
        wow: (0.55, 0.0018 * wow),
        flutter: (6.3, 0.00015 * flut),
        random: 0.45,
        seed: 0x2545_F491,
    };
    let mut ch = if wob.on() {
        match wob.apply(&a.ch, sr, &prog) {
            Some(c) => c,
            None => return a.clone(),
        }
    } else {
        a.ch.clone()
    };
    // ---- saturation
    if sat > 0.0 {
        let pre = (sat * 24.0 * 0.115_129_25).exp();
        let post = 1.0 / pre.powf(0.75);
        let cut = (16000.0 - 8000.0 * sat).min(0.45 * sr);
        let lp_a = 1.0 - (-TAU * cut / sr).exp();
        let dc_a = 1.0 - (-TAU * 12.0 / sr).exp();
        let fade = (sat * 20.0).min(1.0);
        for (c, x) in ch.iter_mut().enumerate() {
            let mut os = Oversampler::new();
            os.set_factor(2);
            let mut lp = tape_curve(x[0] * pre) * post;
            let mut dc = 0.0f32;
            for i in 0..n {
                if prog.stop(n + (c * n + i) / nch) {
                    return a.clone();
                }
                let dry = x[i];
                let y = os.process(dry * pre, tape_curve) * post;
                lp += lp_a * (y - lp);
                dc += dc_a * (lp - dc);
                x[i] = dry + (lp - dc - dry) * fade;
            }
        }
    }
    // ---- age and hiss
    if age > 0.0 || hiss > 0.0 {
        let mut rng = Rng::new(0x1234_5679);
        let cut = (18000.0 * 0.2f32.powf(age)).min(0.45 * sr);
        let lp_a = 1.0 - (-TAU * cut / sr).exp();
        let hp_a = 1.0 - (-TAU * (20.0 + 70.0 * age) / sr).exp();
        let dip_a = 1.0 / (0.05 * sr);
        let dip_period = (0.35 * sr) as u32;
        let pop_rate = 25.0 / sr;
        let att = time_coef(sr, 5.0);
        let rel = time_coef(sr, 400.0);
        let bed = 0.03 * hiss * hiss;
        let mut dip = Wander::default();
        let mut follow_e = frame_peak(&ch, 0);
        let mut lp = [[0.0f32; 2]; 2];
        let mut hp = [0.0f32; 2];
        let mut tilt_n = [0.0f32; 2];
        let mut pop = [0.0f32; 2];
        for c in 0..nch {
            lp[c] = [ch[c][0]; 2];
            hp[c] = 0.0;
        }
        for i in 0..n {
            if prog.stop(2 * n + i) {
                return a.clone();
            }
            let env = frame_peak(&ch, i);
            follow(&mut follow_e, env, att, rel);
            let gate = ((follow_e - 1e-4) * 100.0).clamp(0.0, 1.0);
            let d = dip.tick(&mut rng, dip_period, dip_a);
            let gain = 1.0 - age * 0.45 * ((d - 0.55) / 0.45).max(0.0);
            let age_hiss = 0.012 * age * age.sqrt() * gate;
            let crackle = age > 0.0 && rng.unit() < age * age * pop_rate;
            let pop_amp = (0.02 + 0.06 * rng.unit()) * age * gate;
            let side = rng.unit();
            for c in 0..nch {
                let x = ch[c][i];
                let mut y = x;
                if age > 0.0 {
                    lp[c][0] += lp_a * (x - lp[c][0]);
                    lp[c][1] += lp_a * (lp[c][0] - lp[c][1]);
                    hp[c] += hp_a * (lp[c][1] - hp[c]);
                    y = (lp[c][1] - hp[c]) * gain;
                    if crackle && (nch == 1 || side < 0.7 || (c == 1) == (side > 0.85)) {
                        pop[c] += pop_amp;
                    }
                    y += pop[c];
                    pop[c] *= -0.55;
                    let fade = (age * 10.0).min(1.0);
                    y = x + (y - x) * fade;
                }
                // Hiss is bright: white noise minus part of the last value.
                let nz = rng.bi();
                let h = nz - 0.6 * tilt_n[c];
                tilt_n[c] = nz;
                ch[c][i] = y + h * (age_hiss + bed);
            }
        }
    }
    finish(job, ch, sr)
}

/// An exciter: the band above Freq is driven through a biased soft clip
/// at 2x, the distortion part (minus the clean band) is high-passed again
/// and added.
fn exciter(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, EXCITE_K);
    let sr = a.rate;
    let g = 1.0 + 9.0 * k[1] * 0.01;
    let amt = 2.0 * k[2] * 0.01;
    let _dn = DenormalGuard::new();
    let n = a.len();
    let bias = 0.2f32;
    let curve = move |u: f32| (soft(u + bias) - soft(bias)) / g;
    let hp = || {
        Chain(vec![
            Bq::new(Kind::Hp, sr, k[0], FRAC_1_SQRT_2, 0.0),
            Bq::new(Kind::Hp, sr, k[0], FRAC_1_SQRT_2, 0.0),
        ])
    };
    let prog = Prog::new(job, n * a.channels());
    let mut out = Vec::with_capacity(a.channels());
    for (c, x) in a.ch.iter().enumerate() {
        let mut band = hp();
        let mut post = hp();
        let mut os = Oversampler::new();
        os.set_factor(2);
        let mut y = Vec::with_capacity(n);
        for (i, &s) in x.iter().enumerate() {
            if prog.stop(c * n + i) {
                return a.clone();
            }
            let b = band.tick(s);
            let e = os.process(b * g, curve) - b * soft_slope(bias);
            y.push(s + amt * post.tick(e));
        }
        out.push(y);
    }
    finish(job, out, sr)
}

/// The slope of `soft` at `x` (numerically), to take the clean part out.
fn soft_slope(x: f32) -> f32 {
    (soft(x + 1e-3) - soft(x - 1e-3)) / 2e-3
}

/// An octave-down sub: the low band of the mono mix (Track) drives a
/// flip-flop that turns at each rising zero crossing, so it runs at half
/// the bass frequency; it follows the band's level and goes through a
/// 24 dB low-pass (Tone). The same sub is added to every channel.
fn sub_bass(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, SUB_K);
    let sr = a.rate;
    let level = db_to_gain(k[0]);
    let dry = k[3] * 0.01;
    let _dn = DenormalGuard::new();
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let mono = a.mono();
    let mut det = Chain(vec![
        Bq::new(Kind::Lp, sr, k[1], FRAC_1_SQRT_2, 0.0),
        Bq::new(Kind::Lp, sr, k[1], FRAC_1_SQRT_2, 0.0),
        Bq::new(Kind::Hp, sr, 25.0, FRAC_1_SQRT_2, 0.0),
    ]);
    let mut tone = Chain(vec![
        Bq::new(Kind::Lp, sr, k[2], 0.5412, 0.0),
        Bq::new(Kind::Lp, sr, k[2], 1.3066, 0.0),
    ]);
    det.settle(mono[0]);
    let env_att = time_coef(sr, 2.0);
    let env_rel = time_coef(sr, 30.0);
    let mut env = 0.0f32;
    let mut sq = 1.0f32;
    let mut armed = false;
    let prog = Prog::new(job, n);
    let mut out = vec![vec![0.0f32; n]; a.channels()];
    for i in 0..n {
        if prog.stop(i) {
            return a.clone();
        }
        let b = det.tick(mono[i]);
        follow(&mut env, b.abs(), env_att, env_rel);
        let h = 0.1 * env;
        if b < -h {
            armed = true;
        } else if armed && b > h {
            armed = false;
            sq = -sq;
        }
        let sub = tone.tick(sq * env * 1.4) * level;
        for (o, x) in out.iter_mut().zip(&a.ch) {
            o[i] = x[i] * dry + sub;
        }
    }
    finish(job, out, sr)
}

// ------------------------------------------------------------ lo-fi

/// One medium of the Lo-Fi effect at amount `t` (0..1): the band limits
/// and colour, saturation, wobble, sample-rate and bit reduction, and the
/// noise it brings. Condensed from NIRULOFI's media
/// (plugins/nirulofi/src/medium.rs) plus a sampler and a phone line.
struct Medium {
    hp: (f32, usize),
    lp: (f32, usize),
    peak: (f32, f32, f32),
    shelf: (f32, f32),
    sat: f32,
    wob: Wobble,
    mono: bool,
    /// Sample-and-hold rate (Hz) and bits.
    crush: Option<(f32, f32)>,
    /// Hiss, crackle and hum levels at full Noise.
    hiss: f32,
    crackle: f32,
    hum: f32,
}

fn medium(mode: usize, t: f32) -> Medium {
    let none = Wobble {
        wow: (0.0, 0.0),
        flutter: (0.0, 0.0),
        random: 0.0,
        seed: 1,
    };
    match mode {
        // A 12-bit sampler at 26 kHz, down to 8 bits at about 9 kHz.
        0 => Medium {
            hp: (20.0, 1),
            lp: (0.45 * 26040.0 * (1.0 - 0.65 * t), 2),
            peak: (1000.0, 1.0, 0.0),
            shelf: (120.0, 1.5 * t),
            sat: 0.3 * t,
            wob: none,
            mono: false,
            crush: Some((26040.0 * (1.0 - 0.65 * t), 12.0 - 4.0 * t)),
            hiss: 0.01,
            crackle: 0.0,
            hum: 0.0,
        },
        // AM radio.
        1 => Medium {
            hp: (120.0 + 80.0 * t, 2),
            lp: (4600.0 - 1400.0 * t, 2),
            peak: (1600.0, 1.0, 2.0 + 2.0 * t),
            shelf: (200.0, 0.0),
            sat: 0.4 + 0.8 * t,
            wob: none,
            mono: true,
            crush: None,
            hiss: 0.05,
            crackle: 0.15,
            hum: 0.0,
        },
        // A phone line: narrow band, 8 kHz, few bits, mains buzz.
        2 => Medium {
            hp: (300.0 + 100.0 * t, 4),
            lp: (3400.0 - 800.0 * t, 4),
            peak: (1800.0, 1.2, 3.0 + 2.0 * t),
            shelf: (200.0, 0.0),
            sat: 0.5 + t,
            wob: none,
            mono: true,
            crush: Some((8000.0, 12.0 - 5.0 * t)),
            hiss: 0.02,
            crackle: 0.0,
            hum: 0.04,
        },
        // Vinyl.
        3 => Medium {
            hp: (22.0, 1),
            lp: (18000.0 - 12000.0 * t, 2),
            peak: (1000.0, 1.0, 0.0),
            shelf: (110.0, 1.5),
            sat: 0.0,
            wob: Wobble {
                wow: (0.5556, 0.0012 * t),
                flutter: (0.0, 0.0),
                random: 0.25,
                seed: 0x0B1A_0001,
            },
            mono: false,
            crush: None,
            hiss: 0.004,
            crackle: 0.3,
            hum: 0.0,
        },
        // Cassette.
        _ => Medium {
            hp: (40.0, 1),
            lp: (15000.0 - 9000.0 * t, 2),
            peak: (180.0, 0.8, 1.5),
            shelf: (200.0, 0.0),
            sat: 0.5 + 0.8 * t,
            wob: Wobble {
                wow: (0.9, 0.0012 * t),
                flutter: (6.3, 0.00012 * t),
                random: 0.5,
                seed: 0x0CA5_5E77,
            },
            mono: false,
            crush: None,
            hiss: 0.03,
            crackle: 0.0,
            hum: 0.0,
        },
    }
}

fn medium_chain(m: &Medium, sr: f32) -> Chain {
    let mut c = Chain::default();
    let qs = |n: usize| -> &'static [f32] {
        match n {
            1 => &[FRAC_1_SQRT_2],
            _ => &[0.5412, 1.3066],
        }
    };
    // Stage counts: 1 is 12 dB, 2 is 24 dB, 4 is 48 dB.
    let stages = |n: usize| -> Vec<f32> {
        if n >= 4 {
            BUTTER_Q[2].to_vec()
        } else {
            qs(n).to_vec()
        }
    };
    for q in stages(m.hp.1) {
        c.0.push(Bq::new(Kind::Hp, sr, m.hp.0, q, 0.0));
    }
    if m.lp.0 < 0.45 * sr {
        for q in stages(m.lp.1) {
            c.0.push(Bq::new(Kind::Lp, sr, m.lp.0, q, 0.0));
        }
    }
    if m.peak.2 != 0.0 {
        c.0.push(Bq::new(Kind::Peak, sr, m.peak.0, m.peak.1, m.peak.2));
    }
    if m.shelf.1 != 0.0 {
        c.0.push(Bq::new(Kind::LowShelf, sr, m.shelf.0, 0.707, m.shelf.1));
    }
    c
}

fn lofi(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, LOFI_K);
    let m = medium(k[0] as usize, k[1] * 0.01);
    let noise = k[2] * 0.01;
    let mix = k[3] * 0.01;
    let _dn = DenormalGuard::new();
    let sr = a.rate;
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let prog = Prog::new(job, 2 * n);
    let src = if m.mono && a.stereo() {
        vec![a.mono()]
    } else {
        a.ch.clone()
    };
    let src = if m.wob.on() {
        match m.wob.apply(&src, sr, &prog) {
            Some(c) => c,
            None => return a.clone(),
        }
    } else {
        src
    };
    let nch = src.len();
    let mut rng = Rng::new(0x10F1_5EED);
    let mut chains: Vec<Chain> = (0..nch).map(|_| medium_chain(&m, sr)).collect();
    for (c, ch) in chains.iter_mut().zip(&src) {
        c.settle(ch[0]);
    }
    let sat_g = 1.0 + 2.0 * m.sat;
    let sat_post = sat_g.powf(-0.6);
    let (hold_step, levels) = match m.crush {
        Some((rate, bits)) => ((rate / sr).min(1.0), 2f32.powf(bits - 1.0)),
        None => (1.0, 0.0),
    };
    let mut hold_ph = 1.0f32;
    let mut held = [0.0f32; 2];
    let mut pop = [0.0f32; 2];
    let mut hum_ph = 0.0f32;
    let pop_rate = 30.0 / sr;
    let mut wet = vec![vec![0.0f32; n]; nch];
    for i in 0..n {
        if prog.stop(n + i) {
            return a.clone();
        }
        hold_ph += hold_step;
        let take = hold_ph >= 1.0;
        if take {
            hold_ph -= 1.0;
        }
        hum_ph = (hum_ph + 50.0 / sr).fract();
        let hum = if m.hum > 0.0 && noise > 0.0 {
            let p = TAU * hum_ph;
            m.hum * noise * (p.sin() + 0.5 * (3.0 * p).sin() + 0.3 * (5.0 * p).sin())
        } else {
            0.0
        };
        let crackle = m.crackle > 0.0 && noise > 0.0 && rng.unit() < noise * pop_rate;
        let pop_amp = m.crackle * noise * (0.2 + 0.8 * rng.unit());
        for c in 0..nch {
            let mut x = src[c][i];
            if levels > 0.0 {
                if take {
                    held[c] = (x * levels).round() / levels;
                }
                x = held[c];
            }
            if noise > 0.0 {
                if crackle {
                    pop[c] += pop_amp;
                }
                x += m.hiss * noise * rng.bi() + hum + pop[c];
                pop[c] *= -0.6;
            }
            let y = chains[c].tick(x);
            wet[c][i] = if m.sat > 0.0 {
                soft(y * sat_g) * sat_post
            } else {
                y
            };
        }
    }
    let out =
        a.ch.iter()
            .enumerate()
            .map(|(c, d)| {
                let w = &wet[c.min(nch - 1)];
                if mix >= 1.0 {
                    w.clone()
                } else {
                    d.iter().zip(w).map(|(&d, &w)| d + (w - d) * mix).collect()
                }
            })
            .collect();
    finish(job, out, sr)
}

/// Bit reduction to 2^(bits - 1) steps per polarity (at most 2^bits + 1
/// levels) and sample-and-hold at Rate; Jitter varies each hold length.
fn bitcrush(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, CRUSH_K);
    let h = 2f32.powf(k[0] - 1.0);
    let sr = a.rate;
    let step = (k[1] / sr).min(1.0);
    let jitter = k[2] * 0.01;
    let mix = k[3] * 0.01;
    let n = a.len();
    let nch = a.channels();
    let mut rng = Rng::new(0xB17C_0005);
    let mut ph = 1.0 - step;
    let mut cur = step;
    let mut held = [0.0f32; 2];
    let prog = Prog::new(job, n);
    let mut out = vec![vec![0.0f32; n]; nch];
    for i in 0..n {
        if prog.stop(i) {
            return a.clone();
        }
        ph += cur;
        if ph >= 1.0 {
            ph -= 1.0;
            ph = ph.min(0.999);
            cur = step * (1.0 + jitter * 0.9 * rng.bi());
            for c in 0..nch {
                held[c] = ((a.ch[c][i] * h).round() / h).clamp(-1.0, 1.0);
            }
        }
        for c in 0..nch {
            let d = a.ch[c][i];
            out[c][i] = d + (held[c] - d) * mix;
        }
    }
    finish(job, out, sr)
}

// ------------------------------------------------------------ modulation

/// Ring modulation with a sine, a soft square or a triangle carrier; Drift
/// wanders the carrier up to +-6 %. The carrier starts at zero.
fn ring_mod(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, RING_K);
    let sr = a.rate;
    let shape = k[1] as usize;
    let drift = k[2] * 0.01 * 0.06;
    let mix = k[3] * 0.01;
    let n = a.len();
    let mut rng = Rng::new(0x0216_0001);
    let mut wander = Wander::default();
    let wander_a = 1.0 / (0.3 * sr);
    let period = (0.7 * sr) as u32;
    let mut ph = 0.0f64;
    let prog = Prog::new(job, n);
    let mut out = vec![vec![0.0f32; n]; a.channels()];
    for i in 0..n {
        if prog.stop(i) {
            return a.clone();
        }
        let w = if drift > 0.0 {
            wander.tick(&mut rng, period, wander_a)
        } else {
            0.0
        };
        let p = ph as f32;
        let car = match shape {
            0 => (TAU * p).sin(),
            1 => ((TAU * p).sin() * 12.0).clamp(-1.0, 1.0),
            _ => 4.0 * ((p + 0.25).fract() - 0.5).abs() - 1.0,
        };
        ph = (ph + (k[0] * (1.0 + drift * w) / sr) as f64).fract();
        for (o, x) in out.iter_mut().zip(&a.ch) {
            o[i] = x[i] + (x[i] * car - x[i]) * mix;
        }
    }
    finish(job, out, sr)
}

/// Tremolo; it starts at full level. Stereo offsets the right channel's
/// phase up to half a cycle. The square is smoothed over 2 ms.
fn tremolo(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, TREM_K);
    let sr = a.rate;
    let depth = k[1] * 0.01;
    let shape = k[2] as usize;
    let offs = [0.0f32, 0.5 * k[3] * 0.01];
    let n = a.len();
    let sm = time_coef(sr, 2.0);
    let lfo = |p: f32| -> f32 {
        match shape {
            0 => 0.5 + 0.5 * (TAU * p).cos(),
            1 => 1.0 - 2.0 * ((p + 0.5).fract() - 0.5).abs(),
            _ => {
                if p.fract() < 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    };
    let mut sq = [lfo(offs[0]), lfo(offs[1])];
    let mut ph = 0.0f64;
    let prog = Prog::new(job, n);
    let mut out = vec![vec![0.0f32; n]; a.channels()];
    for i in 0..n {
        if prog.stop(i) {
            return a.clone();
        }
        for c in 0..a.channels() {
            let mut u = lfo((ph as f32 + offs[c]).fract());
            if shape == 2 {
                sq[c] += (u - sq[c]) * sm;
                u = sq[c];
            }
            out[c][i] = a.ch[c][i] * (1.0 - depth * (1.0 - u));
        }
        ph = (ph + (k[0] / sr) as f64).fract();
    }
    finish(job, out, sr)
}

// ------------------------------------------------------------ shape

/// The envelope at frame `t` of `n`: attack, hold and decay from the
/// start, the release ending at the last frame. Lengths in frames;
/// `kc` > 1 makes the attack faster and the decay and release drop
/// sooner, < 1 the opposite.
fn venv_at(t: f32, len: [f32; 4], sus: f32, n: f32, kc: f32) -> f32 {
    let [att, hold, dec, rel] = len;
    let pre = |t: f32| -> f32 {
        if t < att {
            (t / att).powf(1.0 / kc)
        } else if t < att + hold {
            1.0
        } else if t < att + hold + dec {
            sus + (1.0 - sus) * (1.0 - (t - att - hold) / dec).powf(kc)
        } else {
            sus
        }
    };
    let rs = n - rel;
    if rel > 0.0 && t >= rs {
        let p = ((t - rs + 1.0) / rel).min(1.0);
        pre(rs) * (1.0 - p).powf(kc)
    } else {
        pre(t)
    }
}

/// An AHDSR shaped over the input length. Attack, Hold, Decay and Release
/// are in % of the length (scaled down together when they add up to more
/// than 100 %), Sustain is a level in %, Curve bends the segments.
fn volume_envelope(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, VENV_K);
    let n = a.len();
    let nf = n as f32;
    let total = k[0] + k[1] + k[2] + k[4];
    let scale = if total > 100.0 { 100.0 / total } else { 1.0 };
    let f = |p: f32| p * 0.01 * scale * nf;
    let len = [f(k[0]), f(k[1]), f(k[2]), f(k[4])];
    let sus = k[3] * 0.01;
    let kc = 4f32.powf(k[5] * 0.01);
    let prog = Prog::new(job, n);
    let mut out = vec![vec![0.0f32; n]; a.channels()];
    for i in 0..n {
        if prog.stop(i) {
            return a.clone();
        }
        let g = venv_at(i as f32, len, sus, nf, kc);
        for (o, x) in out.iter_mut().zip(&a.ch) {
            o[i] = x[i] * g;
        }
    }
    finish(job, out, a.rate)
}

// ------------------------------------------------------------ stereo

/// Width (mid/side), rotation (degrees), Haas delay (positive delays the
/// right channel) and pan. Pan keeps the near channel and folds the far
/// one into it at an equal-power level; hard pan silences the far side.
/// The output is always stereo.
fn pan_width(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, PAN_K);
    let st = a.to_stereo();
    let n = st.len();
    let sr = a.rate;
    let pan = k[0] * 0.01;
    let width = k[1] * 0.01;
    let (rs, rc) = (k[3].to_radians()).sin_cos();
    let haas = ((k[2].abs() * 0.001 * sr) as usize).min(n);
    let th = pan.abs() * 0.5 * PI;
    let far = ((1.0 - pan.abs()) * 0.5 * PI).sin();
    let fold_in = (std::f32::consts::SQRT_2 - 1.0) * th.sin();
    let prog = Prog::new(job, n);
    let mut l = Vec::with_capacity(n);
    let mut r = Vec::with_capacity(n);
    for i in 0..n {
        if prog.stop(i) {
            return st;
        }
        let (x0, x1) = (st.ch[0][i], st.ch[1][i]);
        let m = 0.5 * (x0 + x1);
        let s = 0.5 * (x0 - x1) * width;
        let (a0, a1) = (m + s, m - s);
        l.push(a0 * rc - a1 * rs);
        r.push(a0 * rs + a1 * rc);
    }
    if haas > 0 {
        let d = if k[2] > 0.0 { &mut r } else { &mut l };
        d.rotate_right(haas);
        d[..haas].fill(0.0);
    }
    if pan < 0.0 {
        for (a0, a1) in l.iter_mut().zip(r.iter_mut()) {
            *a0 += fold_in * *a1;
            *a1 *= far;
        }
    } else if pan > 0.0 {
        for (a0, a1) in l.iter_mut().zip(r.iter_mut()) {
            *a1 += fold_in * *a0;
            *a0 *= far;
        }
    }
    finish(job, vec![l, r], sr)
}

// ------------------------------------------------------------ texture

/// The first slice played `Repeats` times in slots of the slice length,
/// each quieter by Decay and pitched by Pitch more than the one before
/// (by resampling), cut to Gate % of the slot, every other one reversed
/// if asked. After the repeats the input goes on from where the slots
/// end. Seams get 2 ms fades.
fn stutter(v: &[f32], a: &Audio, job: &Job) -> Audio {
    let k = vals(v, STUT_K);
    let sr = a.rate;
    let n = a.len();
    if n == 0 {
        return a.clone();
    }
    let slice = ((k[0] * 0.001 * sr) as usize).clamp(1, n);
    let reps = (k[1].round() as usize).max(1);
    let fade = ((0.002 * sr) as usize).clamp(1, (slice / 4).max(1));
    let reverse = k[5] >= 0.5;
    let slots = reps.min(n.div_ceil(slice));
    let prog = Prog::new(job, slots * a.channels() * BLOCK);
    let gated = ((slice as f32 * k[4] * 0.01) as usize).clamp(1, slice);
    // A single ungated pass runs straight on into the rest.
    let single = reps == 1 && gated == slice;
    let mut out = vec![vec![0.0f32; n]; a.channels()];
    let gain_edge = |j: usize, len: usize, fade_in: bool, fade_out: bool| -> f32 {
        let mut g = 1.0f32;
        if fade_in {
            g = g.min(j as f32 / fade as f32);
        }
        if fade_out {
            g = g.min((len - j) as f32 / fade as f32);
        }
        g.min(1.0)
    };
    let mut step = 0;
    for (c, x) in a.ch.iter().enumerate() {
        let src = &x[..slice];
        for r in 0..reps {
            let start = r * slice;
            if start >= n {
                break;
            }
            if prog.stop(step * BLOCK) {
                return a.clone();
            }
            step += 1;
            let rate = 2f64.powf((r as f64 * k[3] as f64) / 12.0);
            let g = db_to_gain(-k[2] * r as f32);
            let play = gated.min((slice as f64 / rate) as usize).max(1);
            let rev = reverse && r % 2 == 1;
            let room = (n - start).min(play);
            for j in 0..room {
                let p = j as f64 * rate;
                let p = if rev { (slice - 1) as f64 - p } else { p };
                let s = lerp_at(src, p);
                let e = gain_edge(j, play, r > 0, !single);
                out[c][start + j] = s * g * e;
            }
        }
        let cont = reps * slice;
        if cont < n {
            for i in cont..n {
                let j = i - cont;
                let e = if !single {
                    (j as f32 / fade as f32).min(1.0)
                } else {
                    1.0
                };
                out[c][i] = x[i] * e;
            }
        }
    }
    finish(job, out, sr)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                amp * (std::f64::consts::TAU * freq as f64 * i as f64 / SR as f64).sin() as f32
            })
            .collect()
    }

    fn noise(seed: u32, amp: f32, n: usize) -> Vec<f32> {
        let mut r = Noise::new(seed);
        (0..n).map(|_| amp * r.next()).collect()
    }

    fn mono(x: Vec<f32>) -> Audio {
        Audio::new(SR, vec![x])
    }

    fn by_name(name: &str) -> &'static Effect {
        EFFECTS.iter().find(|e| e.name == name).unwrap()
    }

    /// Render `name` with the defaults changed at (index, value) pairs.
    fn run(name: &str, set: &[(usize, f32)], a: &Audio) -> Audio {
        let e = by_name(name);
        let mut v = super::super::defaults(e);
        for &(i, x) in set {
            v[i] = x;
        }
        (e.render)(&v, a, &Job::new())
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
    }

    fn db(x: f32) -> f32 {
        20.0 * x.max(1e-12).log10()
    }

    /// The amplitude of `freq` in `x` (Goertzel, Hann window).
    fn tone_amp(x: &[f32], freq: f32) -> f32 {
        let n = x.len();
        let w = TAU * freq / SR;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        let mut wsum = 0.0f64;
        for (i, &v) in x.iter().enumerate() {
            let h = 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos();
            let p = (w * i as f32) as f64;
            re += (v * h) as f64 * p.cos();
            im += (v * h) as f64 * p.sin();
            wsum += h as f64;
        }
        (2.0 * (re * re + im * im).sqrt() / wsum) as f32
    }

    fn test_input(stereo: bool, n: usize) -> Audio {
        let a = sine(220.0, 0.5, n)
            .iter()
            .zip(noise(3, 0.3, n))
            .map(|(a, b)| a + b)
            .collect::<Vec<f32>>();
        if stereo {
            let b = sine(330.0, 0.6, n);
            Audio::new(SR, vec![a, b])
        } else {
            mono(a)
        }
    }

    fn out_channels(e: &Effect, a: &Audio) -> usize {
        if e.name == "Pan & Width" {
            2
        } else {
            a.channels()
        }
    }

    #[test]
    fn effect_table_is_sound() {
        let mut names: Vec<&str> = EFFECTS.iter().map(|e| e.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), EFFECTS.len());
        for e in EFFECTS {
            assert!(e.knobs.len() <= super::super::MAX_KNOBS, "{}", e.name);
            assert!(e.help.len() < 60, "{}", e.name);
            assert!(!e.tail);
            for k in e.knobs {
                assert!(k.min < k.max, "{} {}", e.name, k.name);
                assert!(
                    (k.min..=k.max).contains(&k.default),
                    "{} {}",
                    e.name,
                    k.name
                );
                assert!(!k.log || k.min > 0.0, "{} {}", e.name, k.name);
            }
        }
    }

    #[test]
    fn defaults_give_finite_output_of_the_right_shape() {
        for stereo in [false, true] {
            let a = test_input(stereo, 12000);
            for e in EFFECTS {
                let v = super::super::defaults(e);
                let job = Job::new();
                let o = (e.render)(&v, &a, &job);
                assert_eq!(o.len(), a.len(), "{}", e.name);
                assert_eq!(o.channels(), out_channels(e, &a), "{}", e.name);
                assert_eq!(o.rate, SR);
                assert!(o.ch.iter().flatten().all(|x| x.is_finite()), "{}", e.name);
                assert!(o.peak() < 8.0, "{} {}", e.name, o.peak());
                assert!((job.progress() - 1.0).abs() < 1e-3, "{}", e.name);
            }
        }
    }

    #[test]
    fn silence_stays_silent() {
        let a = Audio::silence(SR, 2, 6000);
        for e in EFFECTS {
            let mut v = super::super::defaults(e);
            match e.name {
                "Tape" => v[4] = 0.0,
                "Lo-Fi" => v[2] = 0.0,
                _ => {}
            }
            let o = (e.render)(&v, &a, &Job::new());
            assert!(o.peak() < 1e-6, "{} {}", e.name, o.peak());
        }
    }

    #[test]
    fn noise_knobs_make_noise() {
        let a = Audio::silence(SR, 1, 6000);
        assert!(run("Tape", &[(4, 100.0)], &a).peak() > 1e-3);
        for mode in 0..5 {
            let o = run("Lo-Fi", &[(0, mode as f32), (2, 100.0)], &a);
            assert!(o.peak() > 1e-4, "mode {mode}");
        }
    }

    #[test]
    fn extreme_settings_stay_finite() {
        for stereo in [false, true] {
            let a = test_input(stereo, 6000);
            for e in EFFECTS {
                let lo: Vec<f32> = e.knobs.iter().map(|k| k.min).collect();
                let hi: Vec<f32> = e.knobs.iter().map(|k| k.max).collect();
                let alt: Vec<f32> = e
                    .knobs
                    .iter()
                    .enumerate()
                    .map(|(i, k)| if i % 2 == 0 { k.min } else { k.max })
                    .collect();
                let alt2: Vec<f32> = e
                    .knobs
                    .iter()
                    .enumerate()
                    .map(|(i, k)| if i % 2 == 1 { k.min } else { k.max })
                    .collect();
                let bad = vec![f32::NAN; e.knobs.len()];
                for v in [lo, hi, alt, alt2, bad, Vec::new()] {
                    let o = (e.render)(&v, &a, &Job::new());
                    assert_eq!(o.len(), a.len(), "{}", e.name);
                    assert!(
                        o.ch.iter().flatten().all(|x| x.is_finite()),
                        "{} {:?}",
                        e.name,
                        v
                    );
                }
            }
        }
    }

    #[test]
    fn empty_and_tiny_inputs_work() {
        for n in [0, 1, 3] {
            let a = mono(vec![0.5; n]);
            for e in EFFECTS {
                let o = (e.render)(&super::super::defaults(e), &a, &Job::new());
                assert_eq!(o.len(), n, "{}", e.name);
            }
        }
    }

    #[test]
    fn cancel_returns_early() {
        let a = test_input(true, 20000);
        for e in EFFECTS {
            let job = Job::new();
            job.cancel();
            let _ = (e.render)(&super::super::defaults(e), &a, &job);
            assert!(job.progress() < 1.0, "{}", e.name);
        }
    }

    #[test]
    fn filters_start_settled() {
        // A DC input stays flat through a low-pass and the EQ.
        let a = mono(vec![0.5; 2000]);
        let o = run("Filter", &[(0, 1.0), (1, 500.0)], &a);
        assert!(o.ch[0].iter().all(|v| (v - 0.5).abs() < 1e-3));
        let o = run("EQ", &[(0, 6.0)], &a);
        let g = db_to_gain(6.0) * 0.5;
        assert!(o.ch[0].iter().all(|v| (v - g).abs() < 1e-3));
    }

    fn gain_db_at(name: &str, set: &[(usize, f32)], freq: f32) -> f32 {
        let n = 24000;
        let a = mono(sine(freq, 0.25, n));
        let o = run(name, set, &a);
        db(rms(&o.ch[0][n / 2..]) / rms(&a.ch[0][n / 2..]))
    }

    #[test]
    fn eq_boosts_and_cuts_at_the_frequency() {
        let g = gain_db_at("EQ", &[(2, 9.0), (3, 2000.0)], 2000.0);
        assert!((g - 9.0).abs() < 1.0, "{g}");
        let g = gain_db_at("EQ", &[(2, -12.0), (3, 500.0), (4, 2.0)], 500.0);
        assert!((g + 12.0).abs() < 1.0, "{g}");
        let g = gain_db_at("EQ", &[(0, 10.0), (1, 300.0)], 40.0);
        assert!((g - 10.0).abs() < 1.0, "{g}");
        let g = gain_db_at("EQ", &[(5, -8.0)], 20000.0);
        assert!((g + 8.0).abs() < 1.0, "{g}");
        let g = gain_db_at("EQ", &[(0, 10.0), (2, -6.0), (5, 6.0)], 1000.0 * 0.4);
        assert!(g.abs() < 6.0, "{g}");
    }

    #[test]
    fn filter_slopes() {
        // Two octaves past the corner: about 24, 48 and 96 dB down.
        for (slope, min_db, max_db) in [(0.0, 20.0, 28.0), (1.0, 44.0, 52.0), (2.0, 85.0, 200.0)] {
            let hp = -gain_db_at("Filter", &[(0, 0.0), (1, 2000.0), (3, slope)], 500.0);
            assert!(hp > min_db && hp < max_db, "hp {slope} {hp}");
            let lp = -gain_db_at("Filter", &[(0, 1.0), (1, 2000.0), (3, slope)], 8000.0);
            assert!(lp > min_db && lp < max_db, "lp {slope} {lp}");
        }
        let pass = gain_db_at("Filter", &[(0, 1.0), (1, 4000.0)], 200.0);
        assert!(pass.abs() < 0.2);
        let bp = gain_db_at("Filter", &[(0, 2.0), (1, 1000.0)], 1000.0);
        assert!(bp.abs() < 0.5, "{bp}");
        let notch = gain_db_at("Filter", &[(0, 3.0), (1, 1000.0)], 1000.0);
        assert!(notch < -40.0, "{notch}");
        let reso = gain_db_at("Filter", &[(0, 1.0), (1, 1000.0), (2, 100.0)], 1000.0);
        assert!(reso > 15.0, "{reso}");
    }

    #[test]
    fn tilt_tilts() {
        let lo = gain_db_at("Tilt EQ", &[(0, 10.0)], 30.0);
        let hi = gain_db_at("Tilt EQ", &[(0, 10.0)], 18000.0);
        assert!(
            (lo + 5.0).abs() < 1.0 && (hi - 5.0).abs() < 1.0,
            "{lo} {hi}"
        );
    }

    #[test]
    fn compressor_reduces_by_the_ratio() {
        // A full-scale sine: the detector reads about -1.5 dB, 20 dB over
        // the threshold, so 4:1 takes off 15 dB.
        let n = 48000;
        let a = mono(sine(1000.0, 1.0, n));
        let o = run(
            "Compressor",
            &[
                (0, -21.5),
                (1, 4.0),
                (2, 5.0),
                (3, 100.0),
                (4, 0.0),
                (5, 0.0),
            ],
            &a,
        );
        let g = db(rms(&o.ch[0][n / 2..]) / rms(&a.ch[0][n / 2..]));
        assert!((g + 15.0).abs() < 1.5, "{g}");
        // Below the threshold nothing changes.
        let q = mono(sine(1000.0, 0.01, n));
        let o = run("Compressor", &[(4, 0.0)], &q);
        assert!((rms(&o.ch[0]) / rms(&q.ch[0]) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn limiter_holds_the_ceiling() {
        let n = 24000;
        let mut x = noise(9, 0.4, n);
        x[5000] = 3.0;
        x[5001] = -2.5;
        x[0] = 1.5;
        let a = Audio::new(SR, vec![x.clone(), sine(100.0, 1.2, n)]);
        for (input, ceil) in [(0.0, -0.3), (12.0, -6.0), (24.0, -24.0)] {
            let o = run("Limiter", &[(0, input), (1, ceil)], &a);
            let c = db_to_gain(ceil);
            assert!(o.peak() <= c, "{} {}", o.peak(), c);
            assert!(o.peak() > 0.9 * c);
        }
        // Quiet audio passes unchanged.
        let q = mono(sine(200.0, 0.1, n));
        let o = run("Limiter", &[], &q);
        assert!(o.ch[0]
            .iter()
            .zip(&q.ch[0])
            .all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn gate_silences_below_the_threshold() {
        let n = 24000;
        let quiet = mono(sine(300.0, db_to_gain(-50.0), n));
        let o = run("Gate", &[], &quiet);
        assert!(o.peak() == 0.0);
        let loud = mono(sine(300.0, db_to_gain(-10.0), n));
        let o = run("Gate", &[], &loud);
        assert!((rms(&o.ch[0]) / rms(&loud.ch[0]) - 1.0).abs() < 1e-3);
        // Loud then quiet: the quiet half ends up closed.
        let mut x = sine(300.0, 0.3, n);
        for v in x[n / 2..].iter_mut() {
            *v *= 0.001;
        }
        let o = run("Gate", &[], &mono(x));
        assert!(o.ch[0][n - 1000..].iter().all(|v| v.abs() < 1e-7));
        assert!(rms(&o.ch[0][1000..n / 2 - 100]) > 0.2);
    }

    #[test]
    fn transient_shapes_attacks() {
        let n = 24000;
        let mut x = vec![0.0f32; n];
        for (i, v) in x.iter_mut().enumerate().skip(4800) {
            *v = 0.3 * (TAU * 200.0 * i as f32 / SR).sin();
        }
        let a = mono(x);
        let up = run("Transient", &[(0, 100.0)], &a);
        let down = run("Transient", &[(0, -100.0)], &a);
        let head = 4800..4800 + 480;
        let tail = n - 4800..n;
        let h = |o: &Audio| rms(&o.ch[0][head.clone()]);
        let t = |o: &Audio| rms(&o.ch[0][tail.clone()]);
        assert!(h(&up) > 1.5 * h(&a), "{} {}", h(&up), h(&a));
        assert!(h(&down) < 0.7 * h(&a));
        assert!((t(&up) / t(&a) - 1.0).abs() < 0.05);
        let sus = run("Transient", &[(1, -100.0)], &a);
        assert!(t(&sus) < t(&a) * 1.01);
    }

    #[test]
    fn drive_adds_harmonics() {
        let n = 24000;
        let a = mono(sine(500.0, 0.5, n));
        for ty in 0..5 {
            let o = run("Drive", &[(0, ty as f32), (1, 24.0)], &a);
            let x = &o.ch[0][n / 2..];
            let f = tone_amp(x, 500.0);
            let h = tone_amp(x, 1000.0).max(tone_amp(x, 1500.0));
            assert!(h > 0.03 * f, "type {ty} {f} {h}");
        }
        let clean = run("Drive", &[(1, 0.0), (3, 0.0)], &a);
        let x = &clean.ch[0][n / 2..];
        assert!(tone_amp(x, 1500.0) < 1e-3 * tone_amp(x, 500.0));
    }

    #[test]
    fn tape_and_lofi_colour() {
        let n = 24000;
        let a = mono(sine(5000.0, 0.3, n));
        let old = run("Tape", &[(1, 100.0)], &a);
        assert!(rms(&old.ch[0]) < 0.5 * rms(&a.ch[0]));
        let high = mono(sine(9000.0, 0.3, n));
        let radio = run("Lo-Fi", &[(0, 1.0), (2, 0.0)], &high);
        assert!(rms(&radio.ch[0]) < 0.1 * rms(&high.ch[0]));
        // Radio makes stereo mono.
        let st = test_input(true, 6000);
        let radio = run("Lo-Fi", &[(0, 1.0)], &st);
        assert_eq!(radio.ch[0], radio.ch[1]);
    }

    #[test]
    fn bitcrush_quantises_to_the_levels() {
        let a = mono(sine(100.0, 1.0, 4800));
        for bits in [1.0f32, 3.0, 5.0] {
            let o = run("Bitcrush", &[(0, bits), (1, 48000.0)], &a);
            let mut lv: Vec<i64> = o.ch[0].iter().map(|v| (v * 1e6).round() as i64).collect();
            lv.sort_unstable();
            lv.dedup();
            assert!(
                lv.len() <= 2usize.pow(bits as u32) + 1,
                "{bits} {}",
                lv.len()
            );
            assert!(
                lv.len() >= 2usize.pow(bits as u32) - 1,
                "{bits} {}",
                lv.len()
            );
        }
        // Sample and hold at a quarter of the rate holds four frames.
        let o = run("Bitcrush", &[(0, 16.0), (1, 12000.0)], &a);
        let x = &o.ch[0];
        assert!(x[8..12].iter().all(|v| *v == x[8]));
    }

    #[test]
    fn ring_mod_moves_to_sum_and_difference() {
        let n = 48000;
        let a = mono(sine(440.0, 0.5, n));
        let o = run("Ring Mod", &[(0, 200.0)], &a);
        let x = &o.ch[0];
        assert!(tone_amp(x, 440.0) < 0.01);
        assert!((tone_amp(x, 240.0) - 0.25).abs() < 0.02);
        assert!((tone_amp(x, 640.0) - 0.25).abs() < 0.02);
    }

    #[test]
    fn tremolo_modulates() {
        let a = mono(vec![1.0; 48000]);
        let o = run("Tremolo", &[(0, 1.0), (1, 100.0)], &a);
        let x = &o.ch[0];
        assert!((x[0] - 1.0).abs() < 1e-4);
        assert!(x[24000].abs() < 1e-3);
        let st = Audio::new(SR, vec![vec![1.0; 48000], vec![1.0; 48000]]);
        let o = run("Tremolo", &[(0, 1.0), (1, 100.0), (3, 100.0)], &st);
        assert!(o.ch[1][0].abs() < 1e-3 && (o.ch[0][0] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn volume_envelope_shape() {
        let a = mono(vec![1.0; 1000]);
        let set = [
            (0, 10.0),
            (1, 10.0),
            (2, 20.0),
            (3, 50.0),
            (4, 20.0),
            (5, 0.0),
        ];
        let x = run("Volume Envelope", &set, &a).ch[0].clone();
        let near = |i: usize, v: f32| assert!((x[i] - v).abs() < 0.02, "{i} {} {v}", x[i]);
        near(0, 0.0);
        near(50, 0.5);
        near(150, 1.0);
        near(300, 0.75);
        near(600, 0.5);
        near(900, 0.25);
        near(999, 0.0);
        // Curve above zero drops the decay sooner.
        let mut c = set;
        c[5] = (5, 100.0);
        let y = run("Volume Envelope", &c, &a).ch[0].clone();
        assert!(y[300] < x[300]);
    }

    #[test]
    fn pan_and_width() {
        let a = test_input(false, 4800);
        let o = run("Pan & Width", &[(0, -100.0)], &a);
        assert_eq!(o.channels(), 2);
        assert!(o.ch[1].iter().all(|v| v.abs() < 1e-7));
        assert!((rms(&o.ch[0]) / rms(&a.ch[0]) - std::f32::consts::SQRT_2).abs() < 1e-3);
        let o = run("Pan & Width", &[], &a);
        assert_eq!(o.ch[0], a.ch[0]);
        assert_eq!(o.ch[1], a.ch[0]);
        let st = test_input(true, 4800);
        let o = run("Pan & Width", &[(1, 0.0)], &st);
        assert!(o.ch[0]
            .iter()
            .zip(&o.ch[1])
            .all(|(l, r)| (l - r).abs() < 1e-6));
        let o = run("Pan & Width", &[(2, 10.0)], &a);
        assert_eq!(o.ch[1][480..], a.ch[0][..4800 - 480]);
    }

    #[test]
    fn stutter_repeats_the_first_slice() {
        let n = 48000;
        let a = mono(noise(5, 0.5, n));
        let o = run(
            "Stutter",
            &[(0, 100.0), (1, 4.0), (2, 0.0), (3, 0.0), (4, 100.0)],
            &a,
        );
        let x = &o.ch[0];
        let s = 4800;
        for r in 0..4 {
            for j in 200..s - 200 {
                assert!((x[r * s + j] - a.ch[0][j]).abs() < 1e-6, "{r} {j}");
            }
        }
        // After the repeats the input goes on.
        assert!((x[4 * s + 1000] - a.ch[0][4 * s + 1000]).abs() < 1e-6);
        assert_eq!(x.len(), n);
        // Reverse plays the second slot backwards.
        let o = run("Stutter", &[(0, 100.0), (2, 0.0), (5, 1.0)], &a);
        assert!((o.ch[0][s + 1000] - a.ch[0][s - 1 - 1000]).abs() < 1e-6);
        // One repeat with nothing else changes nothing.
        let o = run("Stutter", &[(1, 1.0)], &a);
        assert_eq!(o.ch[0], a.ch[0]);
    }

    #[test]
    fn sub_bass_adds_an_octave_down() {
        let n = 48000;
        let a = mono(sine(100.0, 0.5, n));
        let o = run("Sub Bass", &[(0, 0.0), (3, 0.0)], &a);
        let x = &o.ch[0][n / 2..];
        assert!(tone_amp(x, 50.0) > 0.1, "{}", tone_amp(x, 50.0));
    }

    #[test]
    fn exciter_adds_top() {
        let n = 24000;
        let a = mono(sine(3000.0, 0.3, n));
        let o = run("Exciter", &[(0, 2000.0), (1, 100.0), (2, 100.0)], &a);
        let x = &o.ch[0][n / 2..];
        assert!(tone_amp(x, 6000.0) > 0.003, "{}", tone_amp(x, 6000.0));
    }

    /// Release timing: `cargo test --release -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn render_times_60s_stereo() {
        let n = 60 * 48000;
        let a = test_input(true, n);
        for e in EFFECTS {
            let t = std::time::Instant::now();
            let o = (e.render)(&super::super::defaults(e), &a, &Job::new());
            assert_eq!(o.len(), n);
            let d = t.elapsed().as_secs_f32();
            // Every knob at the middle of its range (all stages on).
            let mid: Vec<f32> = e.knobs.iter().map(|k| 0.5 * (k.min + k.max)).collect();
            let t = std::time::Instant::now();
            let _ = (e.render)(&mid, &a, &Job::new());
            let m = t.elapsed().as_secs_f32();
            println!("{:16} {d:6.3} s  mid {m:6.3} s", e.name);
        }
    }
}

//! The circuits: for each mode a gain range, the fixed voicing before and
//! after the clipper, the clipper itself (run oversampled, see `engine.rs`)
//! and a memoryless version of it for the display's transfer curve.
//!
//! All of it is original modelling from the behaviour of classic circuit
//! types (op-amp soft clippers, diode-to-ground clippers, two-stage
//! transistor fuzzes, starved and rectifying fuzzes), not a copy of any
//! product. The levels are normalised so that a clipper starts to bend
//! near 1.0 after the drive gain.
use crate::params::*;
use niruaudio::dsp::Shape;

/// A soft clipper with slope 1 at zero, limited to +-1 (a rational tanh
/// approximation; the same curve as NIRUTAPE's `soft`). For inner stages
/// with modest gain.
#[inline]
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

// The final clippers, each with its antiderivative for ADAA (`os::Adaa`).
// They are computed in f64 so the difference quotient stays exact.

/// A cubic soft clipper (a diode pair): 1.5 x - 0.5 x^3, flat at +-1.
#[inline]
pub fn clip(x: f64) -> f64 {
    let x = x.clamp(-1.0, 1.0);
    1.5 * x - 0.5 * x * x * x
}

#[inline]
pub fn clip_int(x: f64) -> f64 {
    let a = x.abs();
    if a <= 1.0 {
        let x2 = x * x;
        0.75 * x2 - 0.125 * x2 * x2
    } else {
        a - 0.375
    }
}

#[inline]
fn hard(x: f64) -> f64 {
    x.clamp(-1.0, 1.0)
}

#[inline]
fn hard_int(x: f64) -> f64 {
    let a = x.abs();
    if a <= 1.0 {
        0.5 * x * x
    } else {
        a - 0.5
    }
}

/// Between the cubic knee (h = 0) and a hard clip at +-1 (h = 1).
#[inline]
pub fn knee(x: f64, h: f64) -> f64 {
    clip(x) + (hard(x) - clip(x)) * h
}

#[inline]
pub fn knee_int(x: f64, h: f64) -> f64 {
    clip_int(x) + (hard_int(x) - clip_int(x)) * h
}

/// A transistor-like curve: the positive half clips at 1, the negative
/// half at `k` (k < 1: earlier, asymmetric, even harmonics).
#[inline]
pub fn asym(t: f64, k: f64) -> f64 {
    if t >= 0.0 {
        clip(t)
    } else {
        k * clip(t / k)
    }
}

#[inline]
pub fn asym_int(t: f64, k: f64) -> f64 {
    if t >= 0.0 {
        clip_int(t)
    } else {
        k * k * clip_int(t / k)
    }
}

/// `(u + 1) mod 4` in 0..4 (a cast instead of the slow libm `fmod`).
#[inline]
fn wrap4(u: f64) -> f64 {
    let w = (u + 1.0) * 0.25;
    let f = w as i64 as f64;
    let f = if f > w { f - 1.0 } else { f };
    (w - f) * 4.0
}

/// A triangle wave folder: linear up to +-1, then folds back.
#[inline]
pub fn fold(u: f64) -> f64 {
    let w = wrap4(u);
    if w <= 2.0 {
        w - 1.0
    } else {
        3.0 - w
    }
}

#[inline]
pub fn fold_int(u: f64) -> f64 {
    let w = wrap4(u);
    if w <= 2.0 {
        0.5 * (w - 1.0) * (w - 1.0) - 0.5
    } else {
        0.5 - 0.5 * (3.0 - w) * (3.0 - w)
    }
}

/// The starved fuzz's dead zone for Character `ch` and supply sag 0..1.
#[inline]
pub fn velcro_dead(ch: f32, sag: f32) -> f64 {
    (2.5 * ch * ch * (0.6 + 0.6 * sag.min(1.0))) as f64
}

/// A starved fuzz: a dead zone `d` before an asymmetric hard knee. Small
/// signals vanish: sputter and gating.
#[inline]
pub fn velcro(u: f64, d: f64) -> f64 {
    let m = (u.abs() - d).max(0.0) * (1.0 + d);
    let w = if u >= 0.0 { m } else { -m };
    if w >= 0.0 {
        knee(w, 0.7)
    } else {
        0.7 * knee(w / 0.7, 0.7)
    }
}

#[inline]
pub fn velcro_int(u: f64, d: f64) -> f64 {
    let m = (u.abs() - d).max(0.0) * (1.0 + d);
    let w = if u >= 0.0 { m } else { -m };
    let g = if w >= 0.0 {
        knee_int(w, 0.7)
    } else {
        0.49 * knee_int(w / 0.7, 0.7)
    };
    g / (1.0 + d)
}

/// The bass drive's offset clipper.
pub const BASS_BIAS: f64 = 0.15;

/// What the Character knob does in each mode (shown in the display).
pub const CHARACTER_NAMES: [&str; N_MODES] = [
    "HUMP",
    "HARDNESS",
    "SAW",
    "SCOOP",
    "BIAS",
    "STARVE",
    "OCTAVE DOWN",
    "GRIND",
    "EVEN",
    "GRIT",
    "RATE",
    "LOWS FIRST",
    "EVEN",
    "BRIGHT FIRST",
];

/// The same, as hover help (under 40 characters).
pub const CHARACTER_HELP: [&str; N_MODES] = [
    "Character: mid hump, low to high",
    "Character: soft knee to hard square",
    "Character: the chainsaw EQ, flat to max",
    "Character: mid scoop of the tone stack",
    "Character: transistor bias and sag",
    "Character: starved, gated sputter",
    "Character: level of the octave below",
    "Character: mid growl into the drive",
    "Character: even harmonics (asymmetry)",
    "Character: rectify and noise crackle",
    "Character: sample rate reduction",
    "Character: the lows saturate first",
    "Character: even harmonics (bias)",
    "Character: the highs saturate first",
];

/// One line about each mode, for the display's hover help.
pub const MODE_HELP: [&str; N_MODES] = [
    "Soft overdrive with a mid hump",
    "Op-amp into hard diode clipping",
    "Swedish chainsaw: boosted, high gain",
    "Two-stage fuzz into a scooped tone",
    "Germanium-style fuzz, round or spitty",
    "Starved fuzz that breaks up and gates",
    "Rectified octave up, octave down below",
    "Bass drive with a mid growl",
    "Tape and tube warmth",
    "Folding, rectifying industrial noise",
    "Bit and sample rate destroyer",
    "Mix: tape saturation, lows first",
    "Mix: triode warmth, even harmonics",
    "Mix: console transformer, bright edge",
];

/// Drive gain in dB at 0 % and at 100 %.
pub const GAIN_RANGE: [(f32, f32); N_MODES] = [
    (0.0, 40.0),
    (6.0, 54.0),
    (20.0, 56.0),
    (10.0, 56.0),
    (0.0, 36.0),
    (10.0, 50.0),
    (6.0, 42.0),
    (0.0, 40.0),
    (-6.0, 22.0),
    (0.0, 34.0),
    (0.0, 18.0),
    (-6.0, 24.0),
    (-6.0, 24.0),
    (-6.0, 24.0),
];

/// The output makeup with Auto Level off, in dB at Drive 0, 25, 50, 75 and
/// 100 %: measured so that a guitar-like signal at -18 dBFS RMS comes out
/// at about the same level (`tests::calibrate_static_makeup` prints the
/// table). Auto Level then only has to correct what the signal changes.
pub const MAKEUP: [[f32; 5]; N_MODES] = [
    [2.4, -4.1, -11.0, -15.7, -17.0],    // Drive
    [-5.9, -14.3, -16.7, -17.4, -17.5],  // Distort
    [-19.6, -20.0, -20.1, -20.1, -20.1], // Chainsaw
    [-11.8, -15.5, -16.4, -16.7, -16.8], // Muff
    [-2.1, -9.7, -14.0, -15.4, -16.0],   // Fuzz
    [-4.2, -12.6, -15.1, -16.2, -16.7],  // Velcro
    [-9.0, -14.6, -17.3, -18.1, -18.3],  // Octave
    [-2.7, -10.8, -15.6, -17.1, -17.7],  // Bass
    [5.7, -1.2, -7.8, -13.5, -17.2],     // Warm
    [1.8, -6.2, -9.7, -10.9, -11.9],     // Industrial
    [-3.3, -7.5, -11.2, -13.8, -15.5],   // Crush
    [2.3, -5.1, -12.1, -17.2, -19.8],    // Mix Tape
    [2.9, -4.4, -10.7, -14.2, -15.8],    // Mix Tube
    [2.2, -5.2, -12.5, -18.5, -21.8],    // Mix Console
];

pub fn gain_db(mode: usize, drive: f32) -> f32 {
    let (a, b) = GAIN_RANGE[mode.min(N_MODES - 1)];
    a + (b - a) * (drive * 0.01).clamp(0.0, 1.0)
}

pub fn makeup_db(mode: usize, drive: f32) -> f32 {
    let t = (drive * 0.04).clamp(0.0, 4.0);
    let i = (t as usize).min(3);
    let f = t - i as f32;
    let m = &MAKEUP[mode.min(N_MODES - 1)];
    m[i] + (m[i + 1] - m[i]) * f
}

/// A filter of the fixed voicing: shape, frequency, Q, gain in dB.
pub type Band = Option<(Shape, f32, f32, f32)>;

/// The base-rate voicing of a mode, with `ch` and `tone` in 0..1.
pub struct Voicing {
    pub pre: [Band; 3],
    pub post: [Band; 4],
}

/// Frequencies of the one-pole filters that run inside the oversampled
/// stage (Hz; 0 = not used by the mode).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OsFreqs {
    pub a: f32,
    pub b: f32,
    pub c: f32,
}

pub fn voicing(mode: usize, ch: f32, tone: f32) -> Voicing {
    use Shape::*;
    // Tone sweeps a low-pass exponentially between `lo` and `hi` Hz.
    let lp = |lo: f32, hi: f32| Some((LowPass, lo * (hi / lo).powf(tone), 0.62, 0.0));
    let tilt = |f: f32, db: f32| Some((HighShelf, f, 0.6, (tone - 0.5) * db));
    match mode {
        M_DRIVE => Voicing {
            pre: [None; 3],
            post: [
                lp(600.0, 7800.0),
                Some((HighPass, 45.0, 0.6, 0.0)),
                None,
                None,
            ],
        },
        M_DISTORT => Voicing {
            pre: [Some((HighPass, 30.0, 0.6, 0.0)), None, None],
            post: [lp(450.0, 14000.0), None, None, None],
        },
        M_CHAINSAW => Voicing {
            pre: [
                Some((HighPass, 35.0, 0.6, 0.0)),
                Some((Peak, 100.0, 0.9, 12.0 * ch)),
                Some((Peak, 1250.0, 1.1, 14.0 * ch)),
            ],
            post: [
                Some((Peak, 100.0, 1.0, 8.0 * ch)),
                Some((Peak, 1400.0, 1.4, 9.0 * ch)),
                Some((Peak, 420.0, 0.9, -5.0 * ch)),
                lp(2500.0, 12000.0),
            ],
        },
        M_MUFF => Voicing {
            pre: [None; 3],
            // The tone stack itself is in the engine (a blend of two paths).
            post: [Some((LowPass, 9000.0, 0.6, 0.0)), None, None, None],
        },
        M_FUZZ => Voicing {
            pre: [Some((HighPass, 40.0, 0.6, 0.0)), None, None],
            post: [lp(1200.0, 12000.0), None, None, None],
        },
        M_VELCRO => Voicing {
            pre: [Some((HighPass, 60.0, 0.6, 0.0)), None, None],
            post: [
                lp(1200.0, 11000.0),
                Some((Peak, 900.0, 1.0, 3.0)),
                None,
                None,
            ],
        },
        M_OCTAVE => Voicing {
            // A darker input makes the rectifier track cleanly.
            pre: [Some((LowPass, 2500.0, 0.7, 0.0)), None, None],
            post: [lp(1500.0, 12000.0), None, None, None],
        },
        M_BASS => Voicing {
            pre: [
                Some((HighPass, 50.0, 0.6, 0.0)),
                Some((Peak, 800.0, 0.8, 10.0 * ch)),
                None,
            ],
            post: [
                lp(1500.0, 12000.0),
                Some((Peak, 1600.0, 1.2, 2.0)),
                None,
                None,
            ],
        },
        M_WARM => Voicing {
            // Record pre-emphasis, play de-emphasis (as on tape), then a tilt.
            pre: [Some((HighShelf, 3000.0, 0.6, 4.0)), None, None],
            post: [
                Some((HighShelf, 3000.0, 0.6, -4.0)),
                tilt(2500.0, 10.0),
                Some((LowShelf, 120.0, 0.6, 1.5)),
                None,
            ],
        },
        // The Mix family: an emphasis before the curve and the same taken
        // out after it, so Character chooses what saturates first without
        // changing the clean tone; Tone is a gentle tilt (flat at noon).
        M_MIX_TAPE => Voicing {
            pre: [Some((LowShelf, 180.0, 0.6, 9.0 * ch)), None, None],
            post: [
                Some((LowShelf, 180.0, 0.6, -9.0 * ch)),
                Some((HighShelf, 4500.0, 0.6, (tone - 0.5) * 8.0)),
                Some((LowShelf, 90.0, 0.7, 1.0)),
                None,
            ],
        },
        M_MIX_TUBE => Voicing {
            pre: [None; 3],
            post: [
                Some((HighShelf, 4500.0, 0.6, (tone - 0.5) * 8.0)),
                None,
                None,
                None,
            ],
        },
        M_MIX_CONSOLE => Voicing {
            pre: [Some((HighShelf, 3500.0, 0.6, 9.0 * ch)), None, None],
            post: [
                Some((HighShelf, 3500.0, 0.6, -9.0 * ch)),
                Some((HighShelf, 4500.0, 0.6, (tone - 0.5) * 8.0)),
                Some((Peak, 60.0, 0.8, 0.8)),
                None,
            ],
        },
        M_INDUSTRIAL => Voicing {
            pre: [Some((HighPass, 40.0, 0.6, 0.0)), None, None],
            post: [
                tilt(1500.0, 12.0),
                Some((Peak, 2500.0, 1.0, 3.0)),
                None,
                None,
            ],
        },
        _ => Voicing {
            pre: [None; 3],
            post: [lp(1000.0, 20000.0), None, None, None],
        },
    }
}

/// The one-pole filters inside the oversampled stage.
pub fn os_freqs(mode: usize, drive: f32, ch: f32, g: f32) -> OsFreqs {
    let d = (drive * 0.01).clamp(0.0, 1.0);
    match mode {
        // a: the hump high-pass, b: the op-amp's feedback low-pass that
        // closes as the gain rises.
        M_DRIVE => OsFreqs {
            a: 200.0 * 6.0f32.powf(ch),
            b: 20000.0 * 0.3f32.powf(d),
            c: 0.0,
        },
        // a, b: the two gain-setting branches (low and mid); c: the
        // op-amp's bandwidth, falling with the gain.
        M_DISTORT => OsFreqs {
            a: 60.0,
            b: 1500.0,
            c: (800_000.0 / g.max(1.0)).clamp(2500.0, 30000.0),
        },
        M_CHAINSAW => OsFreqs {
            a: 7000.0,
            b: 0.0,
            c: 0.0,
        },
        // a: input coupling, b: inter-stage low-pass, c: inter-stage coupling.
        M_MUFF => OsFreqs {
            a: 80.0,
            b: 6000.0,
            c: 40.0,
        },
        // c: the sag envelope (as a frequency).
        M_FUZZ | M_VELCRO => OsFreqs {
            a: 9000.0,
            b: 0.0,
            c: 6.0,
        },
        // a: DC removal after the rectifier.
        M_OCTAVE => OsFreqs {
            a: 25.0,
            b: 0.0,
            c: 0.0,
        },
        M_BASS => OsFreqs {
            a: 9000.0,
            b: 0.0,
            c: 0.0,
        },
        _ => OsFreqs::default(),
    }
}

/// The memoryless clipper of a mode for an input `x` (before the drive
/// gain `g`): what the display draws. The engine runs the same curves with
/// the filters of the circuit around them.
pub fn curve(mode: usize, g: f32, ch: f32, x: f32) -> f32 {
    let (g, ch, x) = (g as f64, ch as f64, x as f64);
    let y = match mode {
        M_DRIVE => 0.5 * x + clip(g * x),
        M_DISTORT => knee(g * x, 0.3 + 0.7 * ch),
        M_CHAINSAW => {
            let s = g.sqrt();
            knee(1.5 * s * clip(s * x), 0.5)
        }
        M_MUFF => {
            let s = g.sqrt();
            clip(s * clip(s * x))
        }
        M_FUZZ => {
            let (b, k) = fuzz_bias(ch as f32);
            asym(g * x + b, k) - asym(b, k)
        }
        M_VELCRO => velcro(g * x, velcro_dead(ch as f32, 0.0)),
        M_OCTAVE => {
            let (g1, g2) = octave_gains(g as f32);
            let a = soft(g1 * x as f32) as f64;
            clip(g2 as f64 * (1.4 * a.abs() + 0.25 * a))
        }
        M_BASS => clip(g * x + BASS_BIAS) - clip(BASS_BIAS),
        M_WARM => warm(g as f32 * x as f32, ch as f32) as f64,
        M_MIX_TAPE | M_MIX_CONSOLE => mix_soft(g * x),
        M_MIX_TUBE => {
            let (b, k) = tube_bias(ch as f32);
            asym(g * x + b, k) - asym(b, k)
        }
        M_INDUSTRIAL => {
            let f = fold(g * x);
            f + (f.abs() - f) * 0.5 * ch
        }
        _ => crush_quant(clip(g * x) as f32, crush_step(g_to_drive_hint(g as f32))) as f64,
    };
    y as f32
}

/// The display has only `g`; the bit depth follows Drive, which maps back
/// one to one from the gain in Crush mode.
fn g_to_drive_hint(g: f32) -> f32 {
    let (a, b) = GAIN_RANGE[M_CRUSH];
    ((20.0 * g.max(1e-6).log10() - a) / (b - a)).clamp(0.0, 1.0)
}

/// The Mix family's curve: a cubic knee reached gently (half the input into
/// the knee, so the low drive settings stay nearly clean).
#[inline]
pub fn mix_soft(x: f64) -> f64 {
    clip(0.5 * x) * 2.0
}

#[inline]
pub fn mix_soft_int(x: f64) -> f64 {
    clip_int(0.5 * x) * 4.0
}

/// The triode's bias and negative clip level for Character `ch`: a little
/// asymmetry at 0, clearly even at 1 (far gentler than the fuzz).
#[inline]
pub fn tube_bias(ch: f32) -> (f64, f64) {
    let ch = ch as f64;
    (0.05 + 0.25 * ch, 0.9 - 0.3 * ch)
}

/// The fuzz bias and the negative clip level for Character `ch`: at 0 the
/// curve is symmetric, at 1 strongly biased.
#[inline]
pub fn fuzz_bias(ch: f32) -> (f64, f64) {
    let ch = ch as f64;
    (0.5 * ch, 1.0 - 0.6 * ch)
}

#[inline]
pub fn octave_gains(g: f32) -> (f32, f32) {
    let g1 = g.min(3.0);
    (g1, (g / g1).max(1.0))
}

#[inline]
pub fn warm(u: f32, ch: f32) -> f32 {
    let a = 0.35 * ch;
    (soft(u * 0.8 + a) - soft(a)) * 1.25
}

/// The quantiser step of Crush for Drive 0..1: 16 bits down to 3.
#[inline]
pub fn crush_step(d: f32) -> f32 {
    let bits = 16.0 - 13.0 * d.clamp(0.0, 1.0);
    (-(bits - 1.0) * std::f32::consts::LN_2).exp()
}

#[inline]
pub fn crush_quant(y: f32, step: f32) -> f32 {
    (y / step).round() * step
}

/// The held sample rate of Crush in Hz for Character 0..1.
pub fn crush_rate(ch: f32) -> f32 {
    44100.0 * (-6.0 * ch.clamp(0.0, 1.0) * std::f32::consts::LN_2).exp()
}

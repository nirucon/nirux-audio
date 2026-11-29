//! Sweep: a stereo, tempo-synced sweep filter for the whole synth.
//!
//! A filter (24 dB ladder, 12 dB low-pass, band, high, notch, phaser or a
//! vowel filter) whose frequency is moved between a Low and a High
//! frequency by its own modulator: sine, triangle, saws, square, step
//! patterns, sample and hold or smooth random. The modulator runs in tempo
//! divisions (or free in Hz), locks its phase to the host's song position
//! while the host plays (so sweeps fall on the beat), or restarts on the
//! first note or on every note. The right channel can run up to half a
//! cycle ahead of the left, so the sweep moves across the stereo field.
//!
//! The module depends on nothing but `std`: it takes plain settings
//! ([`Settings`]), a [`Clock`] per call and stereo slices, so another
//! plugin can reuse it as it is. Nothing in [`Sweep::process`] allocates.
//!
//! Click safety: the sweep frequency moves at most 1600 octaves a second
//! (a gate over six octaves opens in about 4 ms), then through a one-pole
//! slew of at least 0.5 ms (more with Smooth), the range, resonance, drive and mix
//! are smoothed, turning the module on or off crossfades over 10 ms and a
//! change of filter type fades the wet signal out, switches and fades back
//! in (4 ms each way). Off (and fully faded out) the module returns
//! without touching the samples, so it is bit-transparent.
//!
//! Stability: the ladder's feedback stays just below self-oscillation
//! (k up to 3.8, with a bounded saturator on the input sum), the SVFs are
//! the trapezoidal (Simper) design, which is stable for any coefficient,
//! the phaser's feedback is below 0.9 through a saturator, and every
//! cutoff is clamped to 0.45 of the sample rate. States that decay below
//! 1e-20 while the input is silent are set to zero, so silence stays
//! exactly silent and no denormals linger.
// Per-channel state arrays read best with an index.
#![allow(clippy::needless_range_loop)]

/// Filter types (append only: a type's index is its stored value).
pub const TYPES: [&str; 7] = [
    "Ladder 24",
    "Low 12",
    "Band",
    "High",
    "Notch",
    "Phaser",
    "Vowel",
];
pub const T_LADDER: usize = 0;
pub const T_LOW: usize = 1;
pub const T_BAND: usize = 2;
pub const T_HIGH: usize = 3;
pub const T_NOTCH: usize = 4;
pub const T_PHASER: usize = 5;
pub const T_VOWEL: usize = 6;

/// Modulator shapes (append only).
pub const SHAPES: [&str; 11] = [
    "Sine",
    "Triangle",
    "Saw Up",
    "Saw Down",
    "Square",
    "Steps 4",
    "Steps 8",
    "Steps 16",
    "Gate 3-3-2",
    "S&H",
    "Smooth",
];
pub const S_SINE: usize = 0;
pub const S_TRI: usize = 1;
pub const S_SAW_UP: usize = 2;
pub const S_SAW_DOWN: usize = 3;
pub const S_SQUARE: usize = 4;
pub const S_SH: usize = 9;
pub const S_SMOOTH: usize = 10;

/// The step patterns of the step shapes (positions in the range, 0 = Low,
/// 1 = High), indexed from `S_STEPS_4`.
const S_STEPS_4: usize = 5;
const PATTERNS: [&[f32]; 4] = [
    // Steps 4: a climbing staircase.
    &[0.0, 0.34, 0.67, 1.0],
    // Steps 8: a Berlin school figure, high accents between low steps.
    &[1.0, 0.25, 0.6, 0.1, 0.8, 0.35, 0.5, 0.0],
    // Steps 16: a wandering sequence.
    &[
        0.1, 0.9, 0.4, 0.7, 0.2, 1.0, 0.5, 0.3, 0.0, 0.8, 0.35, 0.65, 0.15, 0.95, 0.55, 0.25,
    ],
    // Gate 3-3-2: open on the tresillo of eight steps.
    &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0],
];

/// Rates (append only). For the step shapes the rate is one step; for the
/// others one cycle.
pub const RATES: [&str; 18] = [
    "Free", "8 bars", "4 bars", "2 bars", "1 bar", "1/2 D", "1/2", "1/2 T", "1/4 D", "1/4",
    "1/4 T", "1/8 D", "1/8", "1/8 T", "1/16 D", "1/16", "1/16 T", "1/32",
];
/// Quarter notes for each `RATES` entry (0 = free, in Hz).
pub const RATE_BEATS: [f64; 18] = [
    0.0,
    32.0,
    16.0,
    8.0,
    4.0,
    3.0,
    2.0,
    4.0 / 3.0,
    1.5,
    1.0,
    2.0 / 3.0,
    0.75,
    0.5,
    1.0 / 3.0,
    0.375,
    0.25,
    1.0 / 6.0,
    0.125,
];

/// How the modulator's phase is set (append only).
pub const TRIGGERS: [&str; 3] = ["Song", "First note", "Each note"];
pub const TR_SONG: usize = 0;
pub const TR_FIRST: usize = 1;
pub const TR_EACH: usize = 2;

/// The right channel's phase lead (append only).
pub const STEREO: [&str; 8] = [
    "0 deg", "30 deg", "45 deg", "60 deg", "90 deg", "120 deg", "150 deg", "180 deg",
];
pub const STEREO_DEG: [f32; 8] = [0.0, 30.0, 45.0, 60.0, 90.0, 120.0, 150.0, 180.0];

/// The settings, in engine units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// One of `TYPES`.
    pub kind: usize,
    /// One of `SHAPES`.
    pub shape: usize,
    /// Quarter notes per rate unit (a step or a cycle); 0 = free.
    pub beats: f64,
    /// The free rate (a step or a cycle per second).
    pub hz: f32,
    pub low_hz: f32,
    pub high_hz: f32,
    /// 0..1.
    pub reso: f32,
    /// 0..1 (0 to +18 dB into the filter's saturator).
    pub drive: f32,
    /// The right channel's phase lead in degrees (0..180).
    pub stereo_deg: f32,
    /// Start phase, 0..1 of a cycle.
    pub phase: f32,
    /// One of `TRIGGERS`.
    pub trigger: usize,
    /// 0..1: the slew of the position, up to half a rate unit.
    pub smooth: f32,
    /// 0..1.
    pub mix: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            on: false,
            kind: T_LADDER,
            shape: S_SINE,
            beats: 4.0,
            hz: 0.5,
            low_hz: 250.0,
            high_hz: 4000.0,
            reso: 0.3,
            drive: 0.0,
            stereo_deg: 0.0,
            phase: 0.0,
            trigger: TR_SONG,
            smooth: 0.0,
            mix: 1.0,
        }
    }
}

/// The time base for one call: the tempo, and the song position (quarter
/// notes at the first sample) while the host plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub bpm: f64,
    pub song_beats: Option<f64>,
}

/// The shortest slew of the position (seconds), after a limit on how fast
/// the frequency may move (octaves per second: the full ten octaves take
/// about 6 ms, a jump over the usual three to seven octaves 2 to 4 ms).
const MIN_SLEW_S: f32 = 0.0005;
const MAX_OCT_PER_S: f32 = 1600.0;
/// The phaser's allpass chain rings when its notches jump: it glides at a
/// quarter of that speed.
const PHASER_OCT_PER_S: f32 = 400.0;
/// The on/off crossfade and the filter type fade (seconds).
const ON_FADE_S: f32 = 0.010;
const TYPE_FADE_S: f32 = 0.004;
/// The ladder's largest feedback (4 would self-oscillate).
const LADDER_K: f32 = 3.8;

/// A one-pole smoother.
#[derive(Clone, Copy, Debug)]
struct Sm {
    v: f32,
    a: f32,
}

impl Sm {
    #[inline]
    fn next(&mut self, t: f32) -> f32 {
        self.v += (t - self.v) * self.a;
        self.v
    }
}

/// A bounded saturator: slope 1 at zero, never above 2 in magnitude.
#[inline]
fn sat(x: f32) -> f32 {
    2.0 * x / (4.0 + x * x).sqrt()
}

/// A random value in 0..1 for a cycle number.
#[inline]
fn rand01(n: i64) -> f32 {
    let mut h = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66_D1CE_4E5B;
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 29;
    (h >> 40) as f32 / 16_777_216.0
}

/// The number of rate units in one cycle of a shape.
pub fn units_per_cycle(shape: usize) -> usize {
    if (S_STEPS_4..S_STEPS_4 + PATTERNS.len()).contains(&shape) {
        PATTERNS[shape - S_STEPS_4].len()
    } else {
        1
    }
}

/// The modulator at `ph` cycles (unwrapped): a position 0..1 in the range.
/// Phase 0 starts at Low for the smooth shapes and opens on the beat for
/// Saw Down and Square.
pub fn shape_value(shape: usize, ph: f64) -> f32 {
    let cycle = ph.floor();
    let p = (ph - cycle) as f32;
    match shape {
        S_SINE => 0.5 - 0.5 * (std::f32::consts::TAU * p).cos(),
        S_TRI => 1.0 - (2.0 * p - 1.0).abs(),
        S_SAW_UP => p,
        S_SAW_DOWN => 1.0 - p,
        S_SQUARE => {
            if p < 0.5 {
                1.0
            } else {
                0.0
            }
        }
        S_SH => rand01(cycle as i64),
        S_SMOOTH => {
            let (a, b) = (rand01(cycle as i64), rand01(cycle as i64 + 1));
            let t = p * p * (3.0 - 2.0 * p);
            a + (b - a) * t
        }
        s if (S_STEPS_4..S_STEPS_4 + PATTERNS.len()).contains(&s) => {
            let pat = PATTERNS[s - S_STEPS_4];
            pat[((p * pat.len() as f32) as usize).min(pat.len() - 1)]
        }
        _ => 0.5,
    }
}

/// Vowel formants (F1, F2 in Hz, F2's level): U, O, A, E, I.
const VOWELS: [(f32, f32, f32); 5] = [
    (325.0, 700.0, 0.5),
    (450.0, 800.0, 0.6),
    (730.0, 1090.0, 0.7),
    (530.0, 1840.0, 0.5),
    (270.0, 2290.0, 0.45),
];

/// One channel's filter state.
#[derive(Clone, Copy, Debug, Default)]
struct Chan {
    /// Ladder stages, SVF integrators (0, 1 and 2, 3 for the vowel's
    /// second formant) or the phaser's six allpasses.
    s: [f32; 6],
    /// The phaser's feedback.
    fb: f32,
}

impl Chan {
    fn quiet(&self) -> bool {
        self.s.iter().all(|v| v.abs() < 1e-20) && self.fb.abs() < 1e-20
    }
}

/// Simper's SVF: returns (low, band) and updates the two integrators.
#[inline]
fn svf(ic1: &mut f32, ic2: &mut f32, x: f32, g: f32, k: f32) -> (f32, f32) {
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    let a3 = g * a2;
    let v3 = x - *ic2;
    let v1 = a1 * *ic1 + a2 * v3;
    let v2 = *ic2 + a2 * *ic1 + a3 * v3;
    *ic1 = 2.0 * v1 - *ic1;
    *ic2 = 2.0 * v2 - *ic2;
    (v2, v1)
}

pub struct Sweep {
    sr: f32,
    inv_sr: f32,
    /// The free-running position in cycles (unwrapped).
    cycles: f64,
    /// The trigger mode of the last call (for `note_on`).
    trigger: usize,
    /// The rate-limited and the slewed position per channel (0..1).
    lim: [f32; 2],
    pos: [f32; 2],
    primed: bool,
    ch: [Chan; 2],
    /// The on/off fade (0..1) and its step per sample.
    amt: f32,
    on_step: f32,
    /// The filter type that runs, the type fade and its direction.
    kind: usize,
    kfade: f32,
    kdir: f32,
    k_step: f32,
    lo: Sm,
    hi: Sm,
    reso: Sm,
    drive: Sm,
    mix: Sm,
}

impl Sweep {
    pub fn new(sr: f32) -> Self {
        let sr = sr.clamp(8000.0, 768_000.0);
        let a = 1.0 - (-1.0 / (0.02 * sr)).exp();
        let sm = |v: f32| Sm { v, a };
        Sweep {
            sr,
            inv_sr: 1.0 / sr,
            cycles: 0.0,
            trigger: TR_SONG,
            lim: [0.0; 2],
            pos: [0.0; 2],
            primed: false,
            ch: [Chan::default(); 2],
            amt: 0.0,
            on_step: 1.0 / (ON_FADE_S * sr),
            kind: T_LADDER,
            kfade: 1.0,
            kdir: 0.0,
            k_step: 1.0 / (TYPE_FADE_S * sr),
            lo: sm(250f32.log2()),
            hi: sm(4000f32.log2()),
            reso: sm(0.3),
            drive: sm(0.0),
            mix: sm(1.0),
        }
    }

    /// Clear the filters and the fades (the module starts off).
    pub fn reset(&mut self) {
        self.ch = [Chan::default(); 2];
        self.amt = 0.0;
        self.kfade = 1.0;
        self.kdir = 0.0;
        self.primed = false;
        self.cycles = 0.0;
    }

    /// Whether the module changes the sound at all (on or fading out).
    pub fn active(&self) -> bool {
        self.amt > 0.0
    }

    /// The modulator's slewed position per channel (0 = Low, 1 = High).
    pub fn position(&self) -> [f32; 2] {
        self.pos
    }

    /// A note starts; `first` when no other key is down. Restarts the
    /// modulator in the First note and Each note modes.
    pub fn note_on(&mut self, first: bool) {
        if self.trigger == TR_EACH || (self.trigger == TR_FIRST && first) {
            self.cycles = 0.0;
        }
    }

    /// How long the module rings on after its input ends (seconds).
    pub fn tail_s(s: &Settings) -> f32 {
        if s.on {
            0.05
        } else {
            0.0
        }
    }

    /// Filter a stereo slice in place.
    pub fn process(&mut self, s: &Settings, clock: Clock, l: &mut [f32], r: &mut [f32]) {
        self.trigger = s.trigger;
        let n = l.len().min(r.len());
        if !s.on && self.amt <= 0.0 {
            if self.primed {
                self.ch = [Chan::default(); 2];
                self.kfade = 1.0;
                self.kdir = 0.0;
                self.primed = false;
            }
            // Keep the free clock running so turning it on stays in time.
            self.advance_free(s, clock, n);
            return;
        }
        if !self.primed {
            // Start from the current settings, not from a ramp.
            self.primed = true;
            self.kind = s.kind.min(TYPES.len() - 1);
            self.lo.v = s.low_hz.clamp(10.0, 30000.0).log2();
            self.hi.v = s.high_hz.clamp(10.0, 30000.0).log2();
            self.reso.v = s.reso;
            self.drive.v = s.drive;
            self.mix.v = s.mix;
        }
        let kind = s.kind.min(TYPES.len() - 1);
        if kind != self.kind && self.kdir >= 0.0 {
            self.kdir = -1.0;
        }
        // The clock: cycles per second and, while the song plays, the
        // locked position.
        let units = units_per_cycle(s.shape) as f64;
        let bpm = clock.bpm.clamp(10.0, 999.0);
        let unit_s = if s.beats > 0.0 {
            s.beats * 60.0 / bpm
        } else {
            1.0 / (s.hz as f64).clamp(0.001, 200.0)
        };
        let cps = 1.0 / (unit_s * units);
        if s.trigger == TR_SONG && s.beats > 0.0 {
            if let Some(b) = clock.song_beats {
                self.cycles = b / (s.beats * units);
            }
        }
        let dt = cps * self.inv_sr as f64;
        let slew = MIN_SLEW_S + s.smooth.clamp(0.0, 1.0).powi(2) * 0.5 * unit_s as f32;
        let a = 1.0 - (-self.inv_sr / slew).exp();
        // The fastest move of the position per sample.
        let range = (s.high_hz.clamp(10.0, 30000.0).log2() - s.low_hz.clamp(10.0, 30000.0).log2())
            .abs()
            .max(0.1);
        let speed = if self.kind == T_PHASER {
            PHASER_OCT_PER_S
        } else {
            MAX_OCT_PER_S
        };
        let max_step = speed * self.inv_sr / range;
        let offs = [
            s.phase as f64,
            s.phase as f64 + (s.stereo_deg.clamp(0.0, 180.0) / 360.0) as f64,
        ];
        if !(self.pos[0].is_finite() && self.pos[1].is_finite()) {
            self.pos = [0.0; 2];
            self.lim = [0.0; 2];
        }
        let target_on = if s.on { 1.0 } else { 0.0 };
        let lo_t = s.low_hz.clamp(10.0, 30000.0).log2();
        let hi_t = s.high_hz.clamp(10.0, 30000.0).log2();
        let f_max = (0.45 * self.sr).min(20000.0);
        let pi_sr = std::f32::consts::PI * self.inv_sr;
        let mut silent = true;
        for i in 0..n {
            for c in 0..2 {
                let t = shape_value(s.shape, self.cycles + offs[c]);
                let lim = self.lim[c] + (t - self.lim[c]).clamp(-max_step, max_step);
                self.lim[c] = lim;
                self.pos[c] += (lim - self.pos[c]) * a;
            }
            self.cycles += dt;
            // Fades.
            if self.amt != target_on {
                self.amt = if target_on > self.amt {
                    (self.amt + self.on_step).min(1.0)
                } else {
                    (self.amt - self.on_step).max(0.0)
                };
            }
            if self.kdir != 0.0 {
                self.kfade = (self.kfade + self.kdir * self.k_step).clamp(0.0, 1.0);
                if self.kfade <= 0.0 && self.kdir < 0.0 {
                    self.kind = kind;
                    self.ch = [Chan::default(); 2];
                    self.kdir = 1.0;
                } else if self.kfade >= 1.0 && self.kdir > 0.0 {
                    self.kdir = 0.0;
                }
            }
            let lo = self.lo.next(lo_t);
            let hi = self.hi.next(hi_t);
            let reso = self.reso.next(s.reso).clamp(0.0, 1.0);
            let drive = self.drive.next(s.drive).clamp(0.0, 1.0);
            let w = self.mix.next(s.mix).clamp(0.0, 1.0) * self.amt * self.kfade;
            let pre = (drive * 18.0 * 0.115_129_25).exp();
            let post = 1.0 / pre.powf(0.7);
            for c in 0..2 {
                let x = if c == 0 { l[i] } else { r[i] };
                if x != 0.0 {
                    silent = false;
                }
                let fc = (lo + (hi - lo) * self.pos[c]).exp2().clamp(16.0, f_max);
                let wet = self.tick(c, x, fc, pi_sr, reso, pre, post);
                let y = x + (wet - x) * w;
                if c == 0 {
                    l[i] = y;
                } else {
                    r[i] = y;
                }
            }
        }
        if silent {
            for c in self.ch.iter_mut() {
                if c.quiet() {
                    *c = Chan::default();
                }
            }
        }
        for c in self.ch.iter_mut() {
            if c.s.iter().any(|v| !v.is_finite()) || !c.fb.is_finite() {
                *c = Chan::default();
            }
        }
    }

    /// One sample of the running filter type on channel `c`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn tick(
        &mut self,
        c: usize,
        x: f32,
        fc: f32,
        pi_sr: f32,
        reso: f32,
        pre: f32,
        post: f32,
    ) -> f32 {
        let st = &mut self.ch[c];
        let g = (fc * pi_sr).tan();
        match self.kind {
            T_LADDER => {
                let k = LADDER_K * reso;
                let gg = g / (1.0 + g);
                // Partial bass make-up as the resonance rises.
                let xin = x * pre * (1.0 + 0.5 * k);
                let b = st.s.map(|z| (1.0 - gg) * z);
                let sum = gg * gg * gg * b[0] + gg * gg * b[1] + gg * b[2] + b[3];
                let g4 = gg * gg * gg * gg;
                let u = sat((xin - k * sum) / (1.0 + k * g4));
                let mut y = u;
                for j in 0..4 {
                    let v = (y - st.s[j]) * gg;
                    let o = v + st.s[j];
                    st.s[j] = o + v;
                    y = o;
                }
                y * post
            }
            T_LOW | T_BAND | T_HIGH | T_NOTCH => {
                let q = match self.kind {
                    T_LOW | T_HIGH => 0.6 * 40f32.powf(reso),
                    T_BAND => 0.8 * 30f32.powf(reso),
                    _ => 0.35 * 20f32.powf(reso),
                };
                let k = 1.0 / q;
                let xin = if pre > 1.0001 { sat(x * pre) } else { x };
                let (ic1, rest) = st.s.split_at_mut(1);
                let (low, band) = svf(&mut ic1[0], &mut rest[0], xin, g, k);
                let y = match self.kind {
                    T_LOW => low,
                    T_BAND => band * k,
                    T_HIGH => xin - k * band - low,
                    _ => xin - k * band,
                };
                y * post
            }
            T_PHASER => {
                let fb = 0.88 * reso;
                let gg = g / (1.0 + g);
                let xin = if pre > 1.0001 { sat(x * pre) } else { x };
                let mut y = xin + fb * sat(st.fb);
                for j in 0..6 {
                    let v = (y - st.s[j]) * gg;
                    let lp = v + st.s[j];
                    st.s[j] = lp + v;
                    y = 2.0 * lp - y;
                }
                st.fb = y;
                0.5 * (xin + y) * post * 1.2
            }
            _ => {
                // Vowel: the frequency picks the vowel, U at 200 Hz to I
                // at 3.2 kHz.
                let v = ((fc / 200.0).log2() * 0.25).clamp(0.0, 1.0) * 4.0;
                let j = (v as usize).min(3);
                let t = v - j as f32;
                let (a, b) = (VOWELS[j], VOWELS[j + 1]);
                let f1 = a.0 + (b.0 - a.0) * t;
                let f2 = a.1 + (b.1 - a.1) * t;
                let l2 = a.2 + (b.2 - a.2) * t;
                let q = 4.0 + 14.0 * reso;
                let k = 1.0 / q;
                let xin = if pre > 1.0001 { sat(x * pre) } else { x };
                let g1 = (f1 * pi_sr).min(1.5).tan();
                let g2 = (f2 * pi_sr).min(1.5).tan();
                let (s0, rest) = st.s.split_at_mut(1);
                let (s1, rest) = rest.split_at_mut(1);
                let (s2, s3) = rest.split_at_mut(1);
                let (_, b1) = svf(&mut s0[0], &mut s1[0], xin, g1, k);
                let (_, b2) = svf(&mut s2[0], &mut s3[0], xin, g2, k);
                (b1 + l2 * b2) * k * 2.2 * post
            }
        }
    }

    /// Off: move the free clock on by `n` samples.
    fn advance_free(&mut self, s: &Settings, clock: Clock, n: usize) {
        let units = units_per_cycle(s.shape) as f64;
        let unit_s = if s.beats > 0.0 {
            s.beats * 60.0 / clock.bpm.clamp(10.0, 999.0)
        } else {
            1.0 / (s.hz as f64).clamp(0.001, 200.0)
        };
        self.cycles += n as f64 * self.inv_sr as f64 / (unit_s * units);
        // Keep the number small; the random shapes only need a cycle count.
        if self.cycles > 1.0e9 {
            self.cycles = self.cycles.fract();
        }
    }
}

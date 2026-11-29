//! Sweep: the stereo, tempo-synced sweep filter (auto-filter) behind
//! NIRUFX's Sweep mode.
//!
//! This mirrors NIRUSYNTH's `plugins/nirusynth/src/sweep.rs` (copied, not
//! shared, so the plugins stay independent) with the changes an effect
//! needs: there are no notes, so the triggers are Song (lock to the song
//! position while the host plays, free otherwise) and Input (an envelope
//! follower restarts the cycle on transients); an Envelope amount moves the
//! frequency with the input level (auto-wah); a Hold shape parks the
//! modulator at the centre for a pure envelope filter; the module runs one
//! sample at a time inside NIRUFX's loop, and NIRUFX's mode crossfade,
//! Depth fade and Mix replace the synth module's on/off fade and mix.
//!
//! A filter (24 dB ladder, 12 dB low-pass, band, high, notch, phaser or a
//! vowel filter) whose frequency is moved between a Low and a High
//! frequency by its own modulator: sine, triangle, saws, square, step
//! patterns, sample and hold, smooth random or hold. The modulator runs in
//! tempo divisions (or free in Hz). The right channel can run up to half a
//! cycle ahead of the left, so the sweep moves across the stereo field.
//!
//! Click safety: the sweep frequency moves at most 1600 octaves a second
//! (a gate over six octaves opens in about 4 ms), then through a one-pole
//! slew of at least 0.5 ms (more with Smooth), the range and resonance are
//! smoothed and a change of filter type fades the wet signal out, switches
//! and fades back in (4 ms each way).
//!
//! Stability: the ladder's feedback stays just below self-oscillation
//! (k up to 3.8, with a bounded saturator on the input sum), the SVFs are
//! the trapezoidal (Simper) design, which is stable for any coefficient,
//! the phaser's feedback is below 0.9 through a saturator, and every
//! cutoff is clamped to 0.45 of the sample rate, and the resonance fades
//! out below 80 Hz (NIRUFX only), so a sub-bass peak dies within the
//! tail. States that decay below 1e-20 while the input is silent are set
//! to zero, so silence stays exactly silent and no denormals linger.
//! Nothing here allocates.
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

/// Modulator shapes (append only). Hold (NIRUFX only) stays at the centre.
pub const SHAPES: [&str; 12] = [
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
    "Hold",
];
pub const S_SINE: usize = 0;
pub const S_TRI: usize = 1;
pub const S_SAW_UP: usize = 2;
pub const S_SAW_DOWN: usize = 3;
pub const S_SQUARE: usize = 4;
pub const S_SH: usize = 9;
pub const S_SMOOTH: usize = 10;
pub const S_HOLD: usize = 11;

/// The step patterns of the step shapes (positions in the range, 0 = Low,
/// 1 = High), indexed from `S_STEPS_4`.
pub const S_STEPS_4: usize = 5;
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

/// How the modulator's phase is set (append only).
pub const TRIGGERS: [&str; 2] = ["Song", "Input"];
pub const TR_SONG: usize = 0;
pub const TR_INPUT: usize = 1;

/// The settings, in engine units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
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
    /// The right channel's phase lead in degrees (0..180).
    pub stereo_deg: f32,
    /// One of `TRIGGERS`.
    pub trigger: usize,
    /// 0..1: the slew of the position, up to half a rate unit.
    pub smooth: f32,
    /// Octaves the input level adds to the frequency at full level
    /// (negative closes it).
    pub env_oct: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            kind: T_LADDER,
            shape: S_SINE,
            beats: 0.0,
            hz: 0.5,
            low_hz: 250.0,
            high_hz: 4000.0,
            reso: 0.0,
            stereo_deg: 0.0,
            trigger: TR_SONG,
            smooth: 0.0,
            env_oct: 0.0,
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
/// The phaser's allpass chain rings when its notches jump, and the vowel's
/// formants ring when they leap (NIRUFX): they glide at a quarter of that
/// speed.
const PHASER_OCT_PER_S: f32 = 400.0;
/// The filter type fade (seconds).
const TYPE_FADE_S: f32 = 0.004;
/// The ladder's largest feedback (4 would self-oscillate).
const LADDER_K: f32 = 3.8;
/// Below this frequency the resonance fades out (NIRUFX only).
const LOW_RESO_HZ: f32 = 80.0;
/// Input trigger: the shortest time between two restarts (seconds), and
/// the level a transient must reach (about -40 dBFS).
const TRIG_HOLD_S: f32 = 0.06;
const TRIG_FLOOR: f32 = 0.01;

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
    /// The rate-limited and the slewed position per channel (0..1).
    lim: [f32; 2],
    pos: [f32; 2],
    primed: bool,
    ch: [Chan; 2],
    /// The filter type that runs, the type fade and its direction.
    kind: usize,
    kfade: f32,
    kdir: f32,
    k_step: f32,
    lo: Sm,
    hi: Sm,
    reso: Sm,
    /// Per block (`begin`).
    set: Settings,
    dt: f64,
    slew_a: f32,
    max_step: f32,
    offs: [f64; 2],
    silent: bool,
    /// Envelope followers: the level (auto-wah), and fast and slow ones
    /// for the transient trigger.
    env: f32,
    env_att: f32,
    env_rel: f32,
    fast: f32,
    slow: f32,
    fast_rel: f32,
    slow_att: f32,
    slow_rel: f32,
    armed: bool,
    hold: u32,
    hold_len: u32,
    /// The envelope's offset in octaves (smoothed), and the last cutoffs.
    env_off: f32,
    env_step: f32,
    fc: [f32; 2],
    /// Restarts by the Input trigger (for tests).
    pub triggers: u32,
}

impl Sweep {
    pub fn new(sr: f32) -> Self {
        let sr = sr.clamp(8000.0, 768_000.0);
        let a = 1.0 - (-1.0 / (0.02 * sr)).exp();
        let sm = |v: f32| Sm { v, a };
        let coef = |s: f32| 1.0 - (-1.0 / (s * sr)).exp();
        Sweep {
            sr,
            inv_sr: 1.0 / sr,
            cycles: 0.0,
            lim: [0.0; 2],
            pos: [0.0; 2],
            primed: false,
            ch: [Chan::default(); 2],
            kind: T_LADDER,
            kfade: 1.0,
            kdir: 0.0,
            k_step: 1.0 / (TYPE_FADE_S * sr),
            lo: sm(250f32.log2()),
            hi: sm(4000f32.log2()),
            reso: sm(0.0),
            set: Settings::default(),
            dt: 0.0,
            slew_a: 1.0,
            max_step: 1.0,
            offs: [0.0; 2],
            silent: true,
            env: 0.0,
            env_att: coef(0.005),
            env_rel: coef(0.15),
            fast: 0.0,
            slow: 0.0,
            fast_rel: coef(0.012),
            slow_att: coef(0.03),
            slow_rel: coef(0.25),
            armed: true,
            hold: 0,
            hold_len: (TRIG_HOLD_S * sr) as u32,
            env_off: 0.0,
            env_step: MAX_OCT_PER_S / sr,
            fc: [250.0; 2],
            triggers: 0,
        }
    }

    /// Clear the filters and followers; the next block starts at its
    /// settings, not from a ramp. The clock keeps running.
    pub fn reset(&mut self) {
        self.ch = [Chan::default(); 2];
        self.kfade = 1.0;
        self.kdir = 0.0;
        self.primed = false;
        self.env = 0.0;
        self.fast = 0.0;
        self.slow = 0.0;
        self.armed = true;
        self.hold = 0;
    }

    /// Start this filter from rest with type `kind`, carrying on the clock,
    /// the position, the range and the followers of `other` (a bank
    /// crossfade into Sweep mode or to another filter type).
    pub fn start_from(&mut self, other: &Sweep, kind: usize) {
        self.ch = [Chan::default(); 2];
        self.kind = kind.min(TYPES.len() - 1);
        self.kfade = 1.0;
        self.kdir = 0.0;
        self.cycles = other.cycles;
        self.lim = other.lim;
        self.pos = other.pos;
        self.primed = other.primed;
        self.lo.v = other.lo.v;
        self.hi.v = other.hi.v;
        self.reso.v = other.reso.v;
        self.env = other.env;
        self.fast = other.fast;
        self.slow = other.slow;
        self.armed = other.armed;
        self.hold = other.hold;
        self.env_off = other.env_off;
        self.fc = other.fc;
    }

    /// The modulator's slewed position per channel (0 = Low, 1 = High).
    pub fn position(&self) -> [f32; 2] {
        self.pos
    }

    /// The modulator's phase per channel (0..1 of a cycle).
    pub fn phase(&self) -> [f32; 2] {
        let p = |c: f64| (c - c.floor()) as f32;
        [p(self.cycles + self.offs[0]), p(self.cycles + self.offs[1])]
    }

    /// The cycles per second of the last block.
    pub fn cycle_hz(&self) -> f32 {
        (self.dt * self.sr as f64) as f32
    }

    /// The filter frequency per channel at the last sample (Hz).
    pub fn cutoff(&self) -> [f32; 2] {
        self.fc
    }

    /// Set up a block of `n` samples: the clock, the slews and the song
    /// lock. Call `tick` (or `idle`) once per sample after it.
    pub fn begin(&mut self, s: &Settings, clock: Clock) {
        self.set = *s;
        if !self.primed {
            self.primed = true;
            self.kind = s.kind.min(TYPES.len() - 1);
            self.lo.v = s.low_hz.clamp(10.0, 30000.0).log2();
            self.hi.v = s.high_hz.clamp(10.0, 30000.0).log2();
            self.reso.v = s.reso;
            self.env_off = 0.0;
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
        if self.cycles.abs() > 1.0e9 {
            // Keep the number small; the random shapes only need a count.
            self.cycles = self.cycles.fract();
        }
        self.dt = cps * self.inv_sr as f64;
        let slew = MIN_SLEW_S + s.smooth.clamp(0.0, 1.0).powi(2) * 0.5 * unit_s as f32;
        self.slew_a = 1.0 - (-self.inv_sr / slew).exp();
        // The fastest move of the position per sample.
        let range = (s.high_hz.clamp(10.0, 30000.0).log2() - s.low_hz.clamp(10.0, 30000.0).log2())
            .abs()
            .max(0.1);
        let speed = if self.kind == T_PHASER || self.kind == T_VOWEL {
            PHASER_OCT_PER_S
        } else {
            MAX_OCT_PER_S
        };
        self.max_step = speed * self.inv_sr / range;
        self.offs = [0.0, (s.stereo_deg.clamp(0.0, 180.0) / 360.0) as f64];
        if !(self.pos[0].is_finite() && self.pos[1].is_finite()) {
            self.pos = [0.0; 2];
            self.lim = [0.0; 2];
        }
        // Silence over the last block: let decayed states go to zero.
        if self.silent {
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
        self.silent = true;
    }

    /// One sample while the sweep is not heard: the clock moves on, so
    /// switching to Sweep mode stays in time.
    #[inline]
    pub fn idle(&mut self) {
        self.cycles += self.dt;
    }

    /// The followers on the input level `level` (the larger channel);
    /// returns whether a transient restarts the cycle.
    #[inline]
    fn follow(&mut self, level: f32) -> bool {
        let e = if level > self.env {
            self.env_att
        } else {
            self.env_rel
        };
        self.env += (level - self.env) * e;
        if self.set.trigger != TR_INPUT {
            return false;
        }
        if level > self.fast {
            self.fast = level;
        } else {
            self.fast += (level - self.fast) * self.fast_rel;
        }
        let k = if self.fast > self.slow {
            self.slow_att
        } else {
            self.slow_rel
        };
        self.slow += (self.fast - self.slow) * k;
        if self.hold > 0 {
            self.hold -= 1;
        }
        if !self.armed && self.fast < 1.25 * self.slow {
            self.armed = true;
        }
        if self.armed && self.hold == 0 && self.fast > TRIG_FLOOR && self.fast > 2.0 * self.slow {
            self.armed = false;
            self.hold = self.hold_len;
            return true;
        }
        false
    }

    /// Filter one stereo sample `x`; `level` is the input level for the
    /// envelope and the Input trigger. Returns the filtered sample.
    #[inline]
    pub fn tick(&mut self, x: [f32; 2], level: f32) -> [f32; 2] {
        let s = self.set;
        if self.follow(level) {
            self.cycles = 0.0;
            self.triggers = self.triggers.wrapping_add(1);
        }
        for c in 0..2 {
            let t = shape_value(s.shape, self.cycles + self.offs[c]);
            let lim = self.lim[c] + (t - self.lim[c]).clamp(-self.max_step, self.max_step);
            self.lim[c] = lim;
            self.pos[c] += (lim - self.pos[c]) * self.slew_a;
        }
        self.cycles += self.dt;
        if self.kdir != 0.0 {
            self.kfade = (self.kfade + self.kdir * self.k_step).clamp(0.0, 1.0);
            if self.kfade <= 0.0 && self.kdir < 0.0 {
                self.kind = s.kind.min(TYPES.len() - 1);
                self.ch = [Chan::default(); 2];
                self.kdir = 1.0;
            } else if self.kfade >= 1.0 && self.kdir > 0.0 {
                self.kdir = 0.0;
            }
        }
        // The envelope: about -50 dBFS (closed) to -6 dBFS (fully open),
        // already smooth from the follower (5 ms up, 150 ms down).
        // A change of the amount moves no faster than the sweep itself.
        let want = if s.env_oct != 0.0 {
            let db = 6.02 * self.env.max(1e-6).log2();
            s.env_oct * ((db + 50.0) / 44.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.env_off += (want - self.env_off).clamp(-self.env_step, self.env_step);
        let lo = self.lo.next(s.low_hz.clamp(10.0, 30000.0).log2());
        let hi = self.hi.next(s.high_hz.clamp(10.0, 30000.0).log2());
        let reso = self.reso.next(s.reso).clamp(0.0, 1.0);
        let w = self.kfade;
        let f_max = (0.45 * self.sr).min(20000.0);
        let pi_sr = std::f32::consts::PI * self.inv_sr;
        let mut out = [0.0; 2];
        for c in 0..2 {
            if x[c] != 0.0 {
                self.silent = false;
            }
            let fc = (lo + (hi - lo) * self.pos[c] + self.env_off)
                .exp2()
                .clamp(16.0, f_max);
            self.fc[c] = fc;
            // Resonance fades out below 80 Hz, so a sub-bass peak never
            // rumbles on for seconds.
            let r = if fc < LOW_RESO_HZ {
                reso * fc * (1.0 / LOW_RESO_HZ)
            } else {
                reso
            };
            let wet = self.filter(c, x[c], fc, pi_sr, r);
            out[c] = x[c] + (wet - x[c]) * w;
        }
        out
    }

    /// One sample of the running filter type on channel `c`.
    #[inline]
    fn filter(&mut self, c: usize, x: f32, fc: f32, pi_sr: f32, reso: f32) -> f32 {
        let st = &mut self.ch[c];
        let g = (fc * pi_sr).tan();
        match self.kind {
            T_LADDER => {
                let k = LADDER_K * reso;
                let gg = g / (1.0 + g);
                // Partial bass make-up as the resonance rises.
                let xin = x * (1.0 + 0.5 * k);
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
                y
            }
            T_LOW | T_BAND | T_HIGH | T_NOTCH => {
                let q = match self.kind {
                    T_LOW | T_HIGH => 0.6 * 40f32.powf(reso),
                    T_BAND => 0.8 * 30f32.powf(reso),
                    _ => 0.35 * 20f32.powf(reso),
                };
                let k = 1.0 / q;
                let (ic1, rest) = st.s.split_at_mut(1);
                let (low, band) = svf(&mut ic1[0], &mut rest[0], x, g, k);
                match self.kind {
                    T_LOW => low,
                    T_BAND => band * k,
                    T_HIGH => x - k * band - low,
                    _ => x - k * band,
                }
            }
            T_PHASER => {
                let fb = 0.88 * reso;
                let gg = g / (1.0 + g);
                let mut y = x + fb * sat(st.fb);
                for j in 0..6 {
                    let v = (y - st.s[j]) * gg;
                    let lp = v + st.s[j];
                    st.s[j] = lp + v;
                    y = 2.0 * lp - y;
                }
                st.fb = y;
                0.5 * (x + y) * 1.2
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
                let g1 = (f1 * pi_sr).min(1.5).tan();
                let g2 = (f2 * pi_sr).min(1.5).tan();
                let (s0, rest) = st.s.split_at_mut(1);
                let (s1, rest) = rest.split_at_mut(1);
                let (s2, s3) = rest.split_at_mut(1);
                let (_, b1) = svf(&mut s0[0], &mut s1[0], x, g1, k);
                let (_, b2) = svf(&mut s2[0], &mut s3[0], x, g2, k);
                (b1 + l2 * b2) * k * 2.2
            }
        }
    }
}

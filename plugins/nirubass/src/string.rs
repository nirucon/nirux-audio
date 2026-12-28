//! One sounding note on one string: a digital waveguide.
//!
//! The loop is a delay line read with a cubic Lagrange interpolator, a
//! cascade of first-order allpasses for the stiffness (the upper partials
//! run sharp, f_n = n f0 sqrt(1 + B n^2)), a second-order loss filter set from
//! two decay times (the fundamental and the partials near 1 kHz) and a
//! one-sided contact with the frets (the swing past the clearance is cut:
//! clank on slack strings and hard attacks). The excitation is a finger
//! or pick of some width at a position along the string (a comb), plus a
//! recorded attack. Two magnetic pickups read the string at their
//! distance from the bridge (another comb) and sense its velocity, with
//! the field's nonlinearity. A fretless string has a dynamic resonance
//! (mwah) instead of the fret contact.
use crate::perform::LegatoKind;
use crate::transients::{Clip, Player};
use niruaudio::dsp::{Biquad, Noise, Shape};
use std::f32::consts::PI;

/// Dispersion allpasses.
pub const NAP: usize = 6;
/// The control period in samples (pitch, loss and filters move here).
pub const CTL: u32 = 16;
/// The frequency the upper decay time is given at.
pub const F_HIGH: f32 = 2500.0;
/// About where a pluck of strength 1 peaks at a pickup: recorded attacks,
/// fret noises and the clank are given relative to the note's peak and
/// scaled by this.
pub const OUT_UNIT: f32 = 0.019;
/// A pickup's magnetic window along the string, as a fraction of its
/// distance from the bridge (the comb's notches are not infinitely deep).
const APERTURE: f32 = 0.14;
/// Below this level a released note is over.
const SILENT: f32 = 2e-6;

#[derive(Clone, Copy, Debug, Default)]
struct Allpass {
    a: f32,
    x1: f32,
    y1: f32,
}

impl Allpass {
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.a * (x - self.y1) + self.x1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// The phase delay (samples) of one first-order allpass at `w` rad/sample.
pub fn ap_delay(a: f32, w: f32) -> f32 {
    if w < 1e-7 {
        return (1.0 - a) / (1.0 + a);
    }
    let (s, c) = w.sin_cos();
    let ph = (-s).atan2(a + c) - (-a * s).atan2(1.0 + a * c);
    -ph / w
}

/// The loop's loss filter: a gain and a second-order low pass (flat up
/// to its corner, then 12 dB per octave, as a string's partials keep
/// most of their sustain up to the mids and lose the highs fast).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Loss {
    pub g: f32,
    /// The low pass's corner in Hz (0: none).
    pub fc: f32,
}

/// Butterworth low-pass coefficients (b0, b1, b2, a1, a2) at `fc` Hz.
pub fn lp2(sr: f32, fc: f32) -> [f32; 5] {
    if fc <= 0.0 || fc >= sr * 0.45 {
        return [1.0, 0.0, 0.0, 0.0, 0.0];
    }
    let w = 2.0 * std::f64::consts::PI * fc as f64 / sr as f64;
    let (s, c) = w.sin_cos();
    let alpha = s / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
    let a0 = 1.0 + alpha;
    [
        ((1.0 - c) / 2.0 / a0) as f32,
        ((1.0 - c) / a0) as f32,
        ((1.0 - c) / 2.0 / a0) as f32,
        (-2.0 * c / a0) as f32,
        ((1.0 - alpha) / a0) as f32,
    ]
}

/// The same Butterworth low pass as a state-variable filter (Simper's
/// trapezoidal form): the same response as `lp2`, but its state stays
/// valid while the corner moves, so a hand damping the string does not
/// click. Coefficients (a1, a2, a3); none at or above 0.45 sr (bypass).
pub fn svf_lp(sr: f32, fc: f32) -> Option<[f32; 3]> {
    if fc <= 0.0 || fc >= sr * 0.45 {
        return None;
    }
    let g = (std::f64::consts::PI * fc as f64 / sr as f64).tan();
    let k = std::f64::consts::SQRT_2;
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    Some([a1 as f32, a2 as f32, (g * a2) as f32])
}

/// The phase delay (samples) of `lp2(sr, fc)` at `w` rad/sample.
pub fn lp_delay(sr: f32, fc: f32, w: f32) -> f32 {
    let k = lp2(sr, fc);
    let w = (w as f64).max(1e-6);
    let (c1, s1) = (w.cos(), -w.sin());
    let (c2, s2) = ((2.0 * w).cos(), -(2.0 * w).sin());
    let nr = k[0] as f64 + k[1] as f64 * c1 + k[2] as f64 * c2;
    let ni = k[1] as f64 * s1 + k[2] as f64 * s2;
    let dr = 1.0 + k[3] as f64 * c1 + k[4] as f64 * c2;
    let di = k[3] as f64 * s1 + k[4] as f64 * s2;
    let ph = ni.atan2(nr) - di.atan2(dr);
    (-ph / w) as f32
}

/// The loss for decay times `t60_low` at the fundamental `f` and
/// `t60_high` at `F_HIGH`.
pub fn design_loss(sr: f32, f: f32, t60_low: f32, t60_high: f32) -> Loss {
    let t_lo = t60_low.max(0.004);
    let t_hi = t60_high.clamp(0.002, t_lo);
    let g0 = 10f32.powf(-3.0 / (t_lo * f));
    let gh = 10f32.powf(-3.0 / (t_hi * f));
    let ratio = (gh / g0).clamp(1e-4, 0.9999);
    // |H|^2 = 1 / (1 + (f / fc)^4) for a Butterworth low pass.
    let fc = F_HIGH / (1.0 / (ratio * ratio) - 1.0).powf(0.25);
    let fc = fc.max(f * 1.5);
    let fc = if fc >= sr * 0.45 { 0.0 } else { fc };
    let mag0 = if fc > 0.0 {
        (1.0 / (1.0 + (f / fc).powi(4))).sqrt()
    } else {
        1.0
    };
    Loss { g: g0 / mag0, fc }
}

/// The allpass coefficient that makes the loop's partials follow the
/// inharmonicity `b` for a note of `f` Hz (the fundamental stays at `f`),
/// keeping at least 3 samples of plain delay.
pub fn design_dispersion(sr: f32, f: f32, b: f32, loss_fc: f32) -> f32 {
    if b <= 0.0 {
        return 0.0;
    }
    let f0 = f / (1.0 + b).sqrt();
    let mut k = (600.0 / f).round().clamp(3.0, 16.0);
    while k > 2.0 && k * f0 * (1.0 + b * k * k).sqrt() > sr * 0.4 {
        k -= 1.0;
    }
    let fk = k * f0 * (1.0 + b * k * k).sqrt();
    let (w1, wk) = (2.0 * PI * f / sr, 2.0 * PI * fk / sr);
    let p1 = sr / f;
    let pk = k * sr / fk;
    let target = (p1 - pk) - (lp_delay(sr, loss_fc, w1) - lp_delay(sr, loss_fc, wk));
    if target <= 0.0 {
        return 0.0;
    }
    let diff = |a: f32| NAP as f32 * (ap_delay(a, w1) - ap_delay(a, wk));
    let (mut lo, mut hi) = (-0.97f32, 0.0f32);
    for _ in 0..40 {
        let m = 0.5 * (lo + hi);
        if diff(m) > target {
            lo = m;
        } else {
            hi = m;
        }
    }
    let a = 0.5 * (lo + hi);
    // The allpasses' own delay must leave room for the delay line.
    let room = p1 - lp_delay(sr, loss_fc, w1) - 3.0;
    let (mut lo, mut hi) = (-0.97f32, 0.0f32);
    if NAP as f32 * ap_delay(hi, w1) > room {
        return 0.0;
    }
    for _ in 0..40 {
        let m = 0.5 * (lo + hi);
        if NAP as f32 * ap_delay(m, w1) > room {
            lo = m;
        } else {
            hi = m;
        }
    }
    a.max(hi)
}

/// How the fret under the finger moves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum GlideKind {
    /// A hammer-on or pull-off: a quick move.
    Jump,
    /// Along a fretted neck: the pitch steps fret by fret.
    Frets,
    /// Along a fretless neck: a smooth glide.
    Smooth,
    /// Down the neck and off the note.
    Out,
}

#[derive(Clone, Copy, Debug)]
struct Glide {
    from: f32,
    to: f32,
    t: f32,
    step: f32,
    kind: GlideKind,
    /// The share of each fret's time the string takes to move to the
    /// next fret (Frets): at least 3 ms, a jump of the string's length
    /// at once would click through the pickups.
    edge: f32,
}

impl Glide {
    fn pos(&self) -> f32 {
        let t = self.t.clamp(0.0, 1.0);
        match self.kind {
            GlideKind::Jump | GlideKind::Smooth => {
                let s = t * t * (3.0 - 2.0 * t);
                self.from + (self.to - self.from) * s
            }
            GlideKind::Frets => {
                // The finger moves smoothly, the string is stopped by the
                // fret ahead of it toward the bridge.
                let s = t * t * (3.0 - 2.0 * t);
                let x = self.from + (self.to - self.from) * s;
                let up = self.to >= self.from;
                let (k, u) = if up {
                    (x.floor(), x - x.floor())
                } else {
                    (x.ceil(), x.ceil() - x)
                };
                let e = ((u - (1.0 - self.edge)) / self.edge).clamp(0.0, 1.0);
                let e = e * e * (3.0 - 2.0 * e);
                if up {
                    k + e
                } else {
                    k - e
                }
            }
            GlideKind::Out => self.from + (self.to - self.from) * t * t,
        }
    }
}

/// What damps the string now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Damp {
    /// Ringing as plucked.
    Ring,
    /// Let go of: the fretting finger lifts and damps it.
    Released,
    /// Stopped by a hand over some time.
    Muted,
    /// Faded out at once (a new note on this string, all sound off).
    Gone,
}

/// The settings a pluck starts with.
#[derive(Clone, Copy, Debug)]
pub struct PluckSpec {
    /// The open string (Hz) and its slack.
    pub f_open: f32,
    pub slack: f32,
    /// The open string's inharmonicity.
    pub b: f32,
    /// Fret, or the node of a natural harmonic (`harmonic` > 0).
    pub fret: f32,
    pub harmonic: u8,
    pub velocity: f32,
    /// Fraction of the scale from the bridge.
    pub position: f32,
    pub width_ms: f32,
    pub palm: f32,
    pub dead: bool,
    /// Decay times for this note (already scaled for the fret, age and
    /// palm mute).
    pub t60_low: f32,
    pub t60_high: f32,
    /// Fret contact.
    pub clearance: f32,
    pub contact: f32,
    pub clank: f32,
    /// Pickups: distances from the bridge (fraction of the scale) and
    /// the field nonlinearity.
    pub pickup: [f32; 2],
    pub nonlinear: [f32; 2],
    pub fretless: bool,
    pub flat: bool,
    /// The recorded attack and its level.
    pub attack: Clip,
    pub attack_level: f32,
    /// Fret and slide noises 0..1.
    pub noise: f32,
}

pub struct Voice {
    pub on: bool,
    pub damp: Damp,
    /// The fret the string is stopped at now (fractional while sliding).
    pub fret: f32,
    pub harmonic: u8,
    /// Loudness envelope of the output (for the display and stopping).
    pub level: f32,
    /// The plucked strength (for scaling legato taps and noises).
    pub amp: f32,
    sr: f32,
    buf: Box<[f32]>,
    mask: usize,
    w: usize,
    f_open: f32,
    slack: f32,
    b_open: f32,
    bend: f32,
    bend_target: f32,
    bend_k: f32,
    glide: Option<Glide>,
    tm: f32,
    tm_c: f32,
    l_cur: f32,
    l_step: f32,
    ctl: u32,
    aps: [Allpass; NAP],
    ap_a: f32,
    ap_target: f32,
    loss: Loss,
    loss_t: Loss,
    lk: Option<[f32; 3]>,
    lz: [f32; 2],
    /// The loss as it runs, ramped per sample to the control rate's
    /// values (a step in the loop gain or corner, sensed as velocity by
    /// the pickups, would be a click): g, a1, a2, a3, and their steps.
    lrun: [f32; 4],
    lstep: [f32; 4],
    t60: (f32, f32),
    clear: f32,
    contact: f32,
    clank: f32,
    clank_hp: f32,
    clank_x1: f32,
    // Excitation: a smoothed step (finger or pick of a width), minus
    // itself delayed by the pluck position.
    ex_on: bool,
    ex_n: u32,
    ex_w: f32,
    ex_amp: f32,
    ex_d: f32,
    ex_ring: Box<[f32]>,
    ex_mask: usize,
    attack: Player,
    // A short tap (hammer-on, a pull-off's pluck).
    tap_n: u32,
    tap_w: f32,
    tap_amp: f32,
    // Pickups.
    dp: [f32; 2],
    nl: [f32; 2],
    prev_s: [f32; 2],
    vel_norm: f32,
    // Fretless resonance.
    fretless: bool,
    flat: bool,
    mwah: [Biquad; 2],
    env: f32,
    env_peak: f32,
    // Fade for a voice making room.
    fade: f32,
    fade_step: f32,
    // Noises along the neck.
    noise_amt: f32,
    friction: f32,
    fric_phase: f32,
    fric_bp: Biquad,
    click: f32,
    click_hp: f32,
    rng: Noise,
    seed: u32,
    silent_ticks: u32,
    /// Seconds since the pluck (the fretless resonance's sweep).
    age: f32,
    /// What the frets cut off this note, summed (for the tests).
    pub cut_energy: f32,
}

impl Voice {
    /// `max_period` is the longest loop in samples the voice must hold.
    pub fn new(sr: f32, max_period: usize, seed: u32) -> Voice {
        let n = (max_period + 64).next_power_of_two();
        let mut fric_bp = Biquad::default();
        fric_bp.design(Shape::Peak, sr, 2600.0, 1.0, 0.0);
        Voice {
            on: false,
            damp: Damp::Gone,
            fret: 0.0,
            harmonic: 0,
            level: 0.0,
            amp: 0.0,
            sr,
            buf: vec![0.0; n].into_boxed_slice(),
            mask: n - 1,
            w: 0,
            f_open: 41.2,
            slack: 1.0,
            b_open: 0.0,
            bend: 0.0,
            bend_target: 0.0,
            bend_k: 1.0 - (-(CTL as f32) / (0.006 * sr)).exp(),
            glide: None,
            tm: 0.0,
            tm_c: 1.0 - (-1.0 / (0.015 * sr)).exp(),
            l_cur: 100.0,
            l_step: 0.0,
            ctl: 0,
            aps: [Allpass::default(); NAP],
            ap_a: 0.0,
            ap_target: 0.0,
            loss: Loss::default(),
            loss_t: Loss::default(),
            lk: None,
            lrun: [1.0, 1.0, 0.0, 0.0],
            lstep: [0.0; 4],
            lz: [0.0; 2],
            t60: (1.0, 0.1),
            clear: 1.0,
            contact: 1.0,
            clank: 0.0,
            clank_hp: 0.0,
            clank_x1: 0.0,
            ex_on: false,
            ex_n: 0,
            ex_w: 1.0,
            ex_amp: 0.0,
            ex_d: 1.0,
            ex_ring: vec![0.0; n].into_boxed_slice(),
            ex_mask: n - 1,
            attack: Player::default(),
            tap_n: u32::MAX,
            tap_w: 1.0,
            tap_amp: 0.0,
            dp: [10.0; 2],
            nl: [0.0; 2],
            prev_s: [0.0; 2],
            vel_norm: sr / 48000.0,
            fretless: false,
            flat: false,
            mwah: [Biquad::default(); 2],
            env: 0.0,
            env_peak: 1e-6,
            fade: 1.0,
            fade_step: 0.0,
            noise_amt: 0.0,
            friction: 0.0,
            fric_phase: 0.0,
            fric_bp,
            click: 0.0,
            click_hp: 0.0,
            rng: Noise::new(seed),
            seed,
            silent_ticks: 0,
            age: 0.0,
            cut_energy: 0.0,
        }
    }

    /// The pitch now in semitones above the open string (for the display).
    pub fn semitone(&self) -> f32 {
        if self.harmonic > 0 {
            12.0 * (self.harmonic as f32).log2()
        } else {
            self.fret + self.bend
        }
    }

    /// Back to the state after `new` (an engine reset: renders repeat).
    pub fn reset(&mut self) {
        self.clear();
        self.rng = Noise::new(self.seed);
        self.ctl = 0;
        self.bend = 0.0;
        self.bend_target = 0.0;
        self.fric_phase = 0.0;
        self.fric_bp.reset();
        self.click_hp = 0.0;
    }

    /// Silence the voice for a new note.
    fn clear(&mut self) {
        self.on = false;
        self.damp = Damp::Gone;
        self.level = 0.0;
        self.glide = None;
        self.buf.fill(0.0);
        self.ex_ring.fill(0.0);
        self.ex_on = false;
        self.attack.stop();
        self.tap_n = u32::MAX;
        self.friction = 0.0;
        self.click = 0.0;
        self.clank_hp = 0.0;
        self.clank_x1 = 0.0;
        self.prev_s = [0.0; 2];
        for m in self.mwah.iter_mut() {
            *m = Biquad::default();
        }
        self.age = 0.0;
        self.cut_energy = 0.0;
        self.tm = 0.0;
    }

    fn freq(&self) -> f32 {
        let node = self.harmonic.max(1) as f32;
        let st = if self.harmonic > 0 {
            self.bend
        } else {
            self.fret + self.bend
        };
        self.f_open * node * 2f32.powf(st / 12.0) * (1.0 + 0.04 * self.slack * self.tm)
    }

    /// The plain delay that tunes the loop to `f`.
    fn flat_delay(&self, f: f32) -> f32 {
        let w = 2.0 * PI * f / self.sr;
        let l =
            self.sr / f - NAP as f32 * ap_delay(self.ap_a, w) - lp_delay(self.sr, self.loss.fc, w);
        l.clamp(2.0, (self.mask - 8) as f32)
    }

    /// The loss as g and the state-variable coefficients (bypassed it
    /// ramps from a1 = 1, a2 = a3 = 0, where the filter passes its state:
    /// the state follows the input while bypassed).
    fn loss_coefs(&self) -> [f32; 4] {
        match self.lk {
            Some([a1, a2, a3]) => [self.loss.g, a1, a2, a3],
            None => [self.loss.g, 1.0, 0.0, 0.0],
        }
    }

    fn set_decay(&mut self, t60_low: f32, t60_high: f32) {
        let f = self.freq();
        self.loss_t = design_loss(self.sr, f, t60_low, t60_high);
    }

    fn redesign_dispersion(&mut self) {
        let f = self.freq();
        let st = if self.harmonic > 0 {
            0.0
        } else {
            self.fret.max(0.0)
        };
        // A stopped string is shorter: B grows with the square of the
        // frequency it is stopped at (the tension stays).
        // (The six allpasses reach about 80 % of the stiffness they are
        // designed for over the first 30 partials: asked for a quarter
        // more, the measured B matches the string's.)
        let b = 1.25 * self.b_open * 2f32.powf(2.0 * st / 12.0);
        self.ap_target = design_dispersion(self.sr, f, b, self.loss.fc);
    }

    /// Start a note on this voice (it must be free or faded).
    pub fn pluck(&mut self, p: &PluckSpec) {
        self.clear();
        self.on = true;
        self.damp = Damp::Ring;
        self.f_open = p.f_open;
        self.slack = p.slack;
        self.b_open = p.b;
        self.fret = p.fret;
        self.harmonic = p.harmonic;
        self.bend = self.bend_target;
        self.tm = 0.0;
        self.fretless = p.fretless;
        self.flat = p.flat;
        self.noise_amt = p.noise;
        self.fade = 1.0;
        self.fade_step = 0.0;
        self.silent_ticks = 0;
        self.env = 0.0;
        self.env_peak = 1e-6;
        self.lz = [0.0; 2];
        for ap in self.aps.iter_mut() {
            *ap = Allpass::default();
        }
        self.t60 = (p.t60_low, p.t60_high);
        self.set_decay(p.t60_low, p.t60_high);
        self.loss = self.loss_t;
        self.lk = svf_lp(self.sr, self.loss.fc);
        self.lrun = self.loss_coefs();
        self.lstep = [0.0; 4];
        self.redesign_dispersion();
        self.ap_a = self.ap_target;
        for ap in self.aps.iter_mut() {
            ap.a = self.ap_a;
        }
        self.l_cur = self.flat_delay(self.freq());
        self.l_step = 0.0;
        // Slack strings swing further for the same pluck.
        let amp = p.velocity * p.slack;
        self.amp = amp;
        self.clear = p.clearance * (1.0 + 0.035 * p.fret.max(0.0));
        self.contact = if p.harmonic > 0 { 1.0 } else { p.contact };
        self.clank = p.clank * (1.0 - 0.7 * p.palm);
        let period_open = self.sr / p.f_open;
        for k in 0..2 {
            self.dp[k] = (p.pickup[k] * period_open).max(1.0);
            self.nl[k] = p.nonlinear[k];
            self.prev_s[k] = 0.0;
        }
        // The pluck: a step as wide as the finger or the pick, minus the
        // same step delayed by the trip to the bridge and back from the
        // plucking point (the comb that sets which partials sound).
        let node = p.harmonic.max(1) as f32;
        self.ex_on = true;
        self.ex_n = 0;
        self.ex_w = (p.width_ms * 0.001 * self.sr).max(1.0);
        self.ex_amp = amp;
        let period = self.sr / (p.f_open * node * 2f32.powf(p.fret.max(0.0) / 12.0));
        self.ex_d = if p.harmonic > 0 {
            // Plucked near the bridge, the touched node lets only its
            // multiples ring.
            (p.position * period_open).min(period * 0.45)
        } else {
            (p.position * period_open).min(period * 0.5)
        }
        .max(1.0);
        let level = p.attack_level * OUT_UNIT * amp * (1.0 - 0.6 * p.palm);
        if level > 0.0 && !p.dead {
            self.attack.start(p.attack, self.sr, level);
        }
        if p.dead {
            self.attack.stop();
        }
    }

    /// Move to another fret without a new pluck.
    pub fn legato(&mut self, to: f32, kind: LegatoKind, t60_low: f32, t60_high: f32) {
        if !self.on {
            return;
        }
        let from = self.fret;
        let (gk, ms) = match kind {
            LegatoKind::Hammer | LegatoKind::Pull => (GlideKind::Jump, 4.0),
            LegatoKind::Slide { ms } => (
                if self.fretless {
                    GlideKind::Smooth
                } else {
                    GlideKind::Frets
                },
                ms.max(5.0),
            ),
        };
        let step = 1.0 / (ms * 0.001 * self.sr);
        // The smoothstep moves 1.5 times its mean speed in the middle.
        let per_fret = 1.0 / (step * (to - from).abs().max(1.0) * 1.5);
        self.glide = Some(Glide {
            from,
            to,
            t: 0.0,
            step,
            kind: gk,
            edge: (0.003 * self.sr / per_fret).clamp(0.1, 0.7),
        });
        // A hammer taps the string at the new fret, a pull-off plucks it.
        match kind {
            LegatoKind::Hammer => self.tap(0.15, 1.5),
            LegatoKind::Pull => self.tap(0.25, 2.0),
            LegatoKind::Slide { .. } => {}
        }
        self.damp = Damp::Ring;
        self.t60 = (t60_low, t60_high);
        self.set_decay(t60_low, t60_high);
    }

    fn tap(&mut self, strength: f32, width_ms: f32) {
        let lvl = self.env.sqrt().max(self.amp * 0.3);
        self.tap_n = 0;
        self.tap_w = (width_ms * 0.001 * self.sr).max(1.0);
        self.tap_amp = strength * lvl;
    }

    /// Slide down the neck and off the note.
    pub fn slide_out(&mut self, ms: f32) {
        if !self.on {
            return;
        }
        let from = self.fret;
        let to = (from - 12.0)
            .max(from * 0.25 - 1.0)
            .max(-from.max(0.0))
            .max(0.0);
        self.glide = Some(Glide {
            from,
            to: if to >= from - 0.5 { from - 3.0 } else { to },
            t: 0.0,
            step: 1.0 / (ms.max(10.0) * 0.001 * self.sr),
            kind: GlideKind::Out,
            edge: 0.1,
        });
    }

    pub fn set_bend(&mut self, semitones: f32) {
        self.bend_target = semitones;
    }

    /// The finger lifts.
    pub fn release(&mut self) {
        if !self.on || self.damp == Damp::Gone {
            return;
        }
        self.damp = Damp::Released;
        // Damped by the fretting hand within about a tenth of a second;
        // the highs go first.
        self.set_decay(0.09, 0.03);
        // The string leaves the fret: for a moment the open string speaks
        // (more with more noise), unless it is open or fretless.
        if self.fret > 0.5 && !self.fretless && self.harmonic == 0 && self.noise_amt > 0.2 {
            let k = (self.noise_amt - 0.2) / 0.8;
            self.glide = Some(Glide {
                from: self.fret,
                to: self.fret * (1.0 - 0.6 * k),
                t: 0.0,
                step: 1.0 / (0.012 * self.sr),
                kind: GlideKind::Jump,
                edge: 0.1,
            });
        }
    }

    /// A hand stops the string over `ms`.
    pub fn mute(&mut self, ms: f32) {
        if !self.on || self.damp == Damp::Gone {
            return;
        }
        self.damp = Damp::Muted;
        let t = (ms.max(2.0) * 0.001).min(2.0);
        self.set_decay(t, t * 0.4);
    }

    /// Fade out at once (a new note on this string, all sound off).
    pub fn fade_out(&mut self, ms: f32) {
        if !self.on {
            return;
        }
        self.damp = Damp::Gone;
        self.fade_step = 1.0 / (ms.max(0.5) * 0.001 * self.sr);
        // The gain fades it; the string only darkens a little meanwhile.
        self.set_decay(0.25, 0.08);
    }

    fn control(&mut self) {
        // Bend, glide and tension modulation move the pitch.
        self.bend += (self.bend_target - self.bend) * self.bend_k;
        let mut friction = 0.0;
        let mut out_fade = 1.0;
        let mut glide_done = false;
        if let Some(g) = self.glide.as_mut() {
            let before = g.pos();
            g.t += g.step * CTL as f32;
            let now = g.pos();
            // Frets per second, for the friction noise.
            friction = ((now - before).abs() * self.sr / CTL as f32).min(80.0);
            if g.kind == GlideKind::Frets && before.round() != now.round() {
                self.click = 1.0;
            }
            if g.kind == GlideKind::Out {
                out_fade = (1.0 - g.t).clamp(0.0, 1.0);
            }
            self.fret = now;
            if g.t >= 1.0 {
                glide_done = true;
            }
        }
        if glide_done {
            let g = self.glide.take().unwrap();
            if g.kind == GlideKind::Out {
                self.release();
                self.set_decay(0.03, 0.01);
            } else if self.damp == Damp::Ring {
                self.redesign_dispersion();
                self.set_decay(self.t60.0, self.t60.1);
            }
        }
        if self.glide.is_some_and(|g| g.kind == GlideKind::Out) && out_fade < 0.6 {
            // The finger lifts on the way down.
            let t = 0.05 + 2.0 * out_fade;
            self.set_decay(t, t * 0.3);
        }
        self.friction = friction;
        // After a legato note the stiffness of the new length comes in
        // slowly (a coefficient step in the loop would click).
        if self.ap_a != self.ap_target {
            let d = self.ap_target - self.ap_a;
            self.ap_a = if d.abs() < 1e-5 {
                self.ap_target
            } else {
                self.ap_a + d * 0.05
            };
            for ap in self.aps.iter_mut() {
                ap.a = self.ap_a;
            }
        }
        // The loss filter follows its target in a few milliseconds (a hand
        // takes that long to land; faster cuts the travelling wave off
        // and clicks).
        let k = 1.0 - (-(CTL as f32) / (0.005 * self.sr)).exp();
        if self.loss != self.loss_t {
            let (a, b) = (self.loss, self.loss_t);
            let near = (b.g - a.g).abs() < 1e-6 && (a.fc - b.fc).abs() < 0.5;
            self.loss = if near {
                b
            } else {
                // The corner moves in octaves (none counts as Nyquist).
                let top = self.sr * 0.45;
                let fa = if a.fc > 0.0 { a.fc } else { top };
                let fb = if b.fc > 0.0 { b.fc } else { top };
                let fc = fa * (fb / fa).powf(k);
                Loss {
                    g: a.g + (b.g - a.g) * k,
                    fc: if fc >= top * 0.999 { 0.0 } else { fc },
                }
            };
            self.lk = svf_lp(self.sr, self.loss.fc);
        }
        let to = self.loss_coefs();
        for i in 0..4 {
            self.lstep[i] = (to[i] - self.lrun[i]) / CTL as f32;
        }
        let target = self.flat_delay(self.freq());
        self.l_step = (target - self.l_cur) / CTL as f32;
        self.age += CTL as f32 / self.sr;
        if self.fretless {
            // Mwah: the string lies along the fingerboard and buzzes on
            // the wood; a resonance that sweeps down after the attack and
            // as the note's energy falls.
            let r = (self.env / self.env_peak.max(1e-9)).sqrt().clamp(0.0, 1.0);
            let sweep = (-self.age / (0.16 + 0.12 * self.amp.min(1.5))).exp();
            let fc = 340.0 + 1100.0 * sweep * r.powf(0.7);
            let db = 3.0 + 9.0 * sweep * r.powf(0.5);
            for m in self.mwah.iter_mut() {
                m.design(Shape::Peak, self.sr, fc, 1.8, db);
            }
        }
    }

    /// Advance one sample: the neck and the bridge pickup.
    #[inline]
    pub fn tick(&mut self) -> (f32, f32) {
        if self.ctl == 0 {
            self.control();
        }
        self.ctl = (self.ctl + 1) % CTL;
        self.l_cur += self.l_step;
        let mask = self.mask;
        let buf = &self.buf;
        // Read the loop: cubic Lagrange around the delay.
        let d = self.l_cur;
        let di = d as usize;
        let f = d - di as f32;
        let t = 1.0 + f;
        let at = |k: usize| buf[(self.w.wrapping_sub(k)) & mask];
        let (x0, x1, x2, x3) = (at(di - 1), at(di), at(di + 1), at(di + 2));
        let c0 = -(t - 1.0) * (t - 2.0) * (t - 3.0) / 6.0;
        let c1 = t * (t - 2.0) * (t - 3.0) / 2.0;
        let c2 = -t * (t - 1.0) * (t - 3.0) / 2.0;
        let c3 = t * (t - 1.0) * (t - 2.0) / 6.0;
        let mut y = c0 * x0 + c1 * x1 + c2 * x2 + c3 * x3;
        for ap in self.aps.iter_mut() {
            y = ap.tick(y);
        }
        // The loss: transposed direct form II.
        for i in 0..4 {
            self.lrun[i] += self.lstep[i];
        }
        let [g, a1, a2, a3] = self.lrun;
        let lo = if self.lk.is_some() || a2 > 0.0 {
            let [ic1, ic2] = self.lz;
            let v3 = y - ic2;
            let v1 = a1 * ic1 + a2 * v3;
            let v2 = ic2 + a2 * ic1 + a3 * v3;
            self.lz = [2.0 * v1 - ic1, 2.0 * v2 - ic2];
            v2
        } else {
            // Bypassed: the state follows, as a filter at the top would
            // (no step when the corner comes down).
            self.lz = [0.0, y];
            y
        };
        y = g * lo;
        // The frets: the swing past the clearance is cut.
        let mut cut = 0.0;
        if y > self.clear {
            let lim = self.clear + (y - self.clear) * self.contact;
            cut = y - lim;
            y = lim;
            self.cut_energy += cut * cut;
        }
        self.tm += (y * y - self.tm) * self.tm_c;
        // Excitation.
        let mut e = 0.0;
        if self.ex_on {
            let n = self.ex_n as f32;
            let s = if n < self.ex_w {
                self.ex_amp * 0.5 * (1.0 - (PI * n / self.ex_w).cos())
            } else {
                self.ex_amp
            };
            let i = self.ex_n as usize;
            self.ex_ring[i & self.ex_mask] = s;
            let back = n - self.ex_d;
            let sd = if back < 0.0 {
                0.0
            } else {
                let bi = back as usize;
                let bf = back - bi as f32;
                let a = self.ex_ring[bi & self.ex_mask];
                let b = if bi < i {
                    self.ex_ring[(bi + 1) & self.ex_mask]
                } else {
                    a
                };
                a + (b - a) * bf
            };
            e += s - sd;
            self.ex_n += 1;
            if n > self.ex_w + self.ex_d + 4.0 {
                self.ex_on = false;
            }
        }
        if self.tap_n != u32::MAX {
            let n = self.tap_n as f32;
            if n < self.tap_w {
                // A raised cosine: smooth in displacement and in velocity
                // (the pickups sense the velocity, a corner would click).
                e += self.tap_amp * 0.5 * (1.0 - (2.0 * PI * n / self.tap_w).cos());
                self.tap_n += 1;
            } else {
                self.tap_n = u32::MAX;
            }
        }
        let x = y + e;
        self.buf[self.w & mask] = x;
        // Pickups: displacement at the pickup (the comb), then its
        // velocity, bent by the magnet's field.
        let mut out = [0.0f32; 2];
        for (k, o) in out.iter_mut().enumerate() {
            let tap = |dd: f32| {
                let i = dd as usize;
                let fr = dd - i as f32;
                let a = self.buf[self.w.wrapping_sub(i) & mask];
                let b = self.buf[self.w.wrapping_sub(i + 1) & mask];
                a + (b - a) * fr
            };
            let dd = self.dp[k];
            let s = x - 0.5 * (tap(dd * (1.0 - APERTURE)) + tap(dd * (1.0 + APERTURE)));
            let v = (s - self.prev_s[k]) * self.vel_norm;
            self.prev_s[k] = s;
            *o = v * (1.0 + 2.0 * self.nl[k] * s.clamp(-2.0, 2.0));
        }
        self.w = self.w.wrapping_add(1);
        // The clank of the string on the frets: what was cut, bright.
        let hp = cut - self.clank_x1 + 0.6 * self.clank_hp;
        self.clank_x1 = cut;
        self.clank_hp = hp;
        let mut extra = hp * self.clank * 2.0 * OUT_UNIT;
        // Frets passing under a sliding finger, and the friction.
        if self.click > 0.001 {
            let n = self.rng.next();
            self.click_hp = n - self.click_hp * 0.2;
            extra += self.click_hp * self.click * 0.25 * OUT_UNIT * self.noise_amt * self.amp;
            self.click *= 0.85;
        }
        if self.friction > 0.05 && self.noise_amt > 0.0 {
            // Roundwounds buzz at the rate the windings pass the finger.
            let speed = self.friction;
            let rate = speed * 26.0 / 0.9;
            self.fric_phase += rate / self.sr;
            self.fric_phase -= self.fric_phase.floor();
            let buzz = if self.flat {
                0.0
            } else {
                self.fric_phase - 0.5
            };
            let nz = self.rng.next();
            let src = self
                .fric_bp
                .tick(buzz * 0.8 + nz * if self.flat { 0.3 } else { 0.4 });
            extra += src * (speed / 30.0).min(1.0) * 0.12 * OUT_UNIT * self.noise_amt * self.amp;
        }
        if self.attack.active() {
            // The recorded attack is a pickup's signal already: it goes
            // to the output, not around the loop.
            extra += self.attack.tick();
        }
        out[0] += extra;
        out[1] += extra;
        if self.fretless {
            out[0] = self.mwah[0].tick(out[0]);
            out[1] = self.mwah[1].tick(out[1]);
        }
        // Envelope (the mwah follows it, a voice stops on it).
        let p = y * y;
        self.env = if p > self.env {
            p
        } else {
            self.env + (p - self.env) * 0.0005
        };
        if self.env > self.env_peak {
            self.env_peak = self.env;
        }
        let mut gain = 1.0 / self.slack;
        if self.fade_step > 0.0 {
            self.fade = (self.fade - self.fade_step).max(0.0);
            let f = self.fade;
            gain *= f * f * (3.0 - 2.0 * f);
        }
        let lvl = out[0].abs().max(out[1].abs()) * gain;
        self.level = if lvl > self.level {
            lvl
        } else {
            self.level * 0.9995
        };
        if self.ctl == 0 {
            self.check_silence();
        }
        (out[0] * gain, out[1] * gain)
    }

    fn check_silence(&mut self) {
        let done = (self.damp != Damp::Ring || self.fade_step > 0.0)
            && !self.ex_on
            && !self.attack.active()
            && (self.env < SILENT * SILENT && self.level < SILENT || self.fade <= 0.0);
        if done {
            self.silent_ticks += 1;
            if self.silent_ticks > 4 || self.fade <= 0.0 {
                self.on = false;
                self.damp = Damp::Gone;
                self.level = 0.0;
            }
        } else {
            self.silent_ticks = 0;
        }
        // A ringing note that has died away on its own is over too.
        if self.damp == Damp::Ring && !self.ex_on && self.env < 1e-14 && self.level < 1e-7 {
            self.on = false;
            self.damp = Damp::Gone;
            self.level = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loss_filter_gives_the_decay_times() {
        let sr = 48000.0;
        let f = 41.2;
        let l = design_loss(sr, f, 10.0, 0.2);
        let mag = |hz: f32| l.g / (1.0 + (hz / l.fc).powi(4)).sqrt();
        // dB per period times periods per second = dB per second.
        let rate = |hz: f32| -20.0 * mag(hz).log10() * f;
        assert!((rate(f) - 6.0).abs() < 0.05, "{}", rate(f));
        assert!((rate(F_HIGH) - 300.0).abs() < 3.0, "{}", rate(F_HIGH));
        // The mids keep most of their sustain.
        assert!(rate(330.0) < 8.0, "{}", rate(330.0));
        // The biquad is what the formula says.
        let k = lp2(sr, l.fc);
        let w = 2.0 * PI * 1000.0 / sr;
        let (c1, s1, c2, s2) = (w.cos(), -w.sin(), (2.0 * w).cos(), -(2.0 * w).sin());
        let n = ((k[0] + k[1] * c1 + k[2] * c2).powi(2) + (k[1] * s1 + k[2] * s2).powi(2)).sqrt();
        let d = ((1.0 + k[3] * c1 + k[4] * c2).powi(2) + (k[3] * s1 + k[4] * s2).powi(2)).sqrt();
        assert!((n / d - mag(1000.0) / l.g).abs() < 1e-3);
    }

    #[test]
    fn the_state_variable_loss_is_the_same_filter_as_lp2() {
        let sr = 48000.0;
        for fc in [120.0f32, 900.0, 4000.0, 15000.0] {
            let k = lp2(sr, fc);
            let [a1, a2, a3] = svf_lp(sr, fc).unwrap();
            let (mut z, mut ic) = ([0.0f32; 2], [0.0f32; 2]);
            for n in 0..2000 {
                let x = if n == 0 { 1.0 } else { 0.0 };
                let lo = k[0] * x + z[0];
                z[0] = k[1] * x - k[3] * lo + z[1];
                z[1] = k[2] * x - k[4] * lo;
                let v3 = x - ic[1];
                let v1 = a1 * ic[0] + a2 * v3;
                let v2 = ic[1] + a2 * ic[0] + a3 * v3;
                ic = [2.0 * v1 - ic[0], 2.0 * v2 - ic[1]];
                assert!((lo - v2).abs() < 1e-5, "{fc} Hz, sample {n}: {lo} {v2}");
            }
        }
    }

    #[test]
    fn the_dispersion_makes_the_partials_sharp_as_b_says() {
        let sr = 48000.0;
        for (f, b) in [(23.12f32, 1.9e-4f32), (41.2, 1e-4), (98.0, 6e-5)] {
            let fc = 1500.0;
            let a = design_dispersion(sr, f, b, fc);
            assert!(a < 0.0 && a > -0.97, "{a}");
            let w = |hz: f32| 2.0 * PI * hz / sr;
            let lflat = sr / f - NAP as f32 * ap_delay(a, w(f)) - lp_delay(sr, fc, w(f));
            assert!(lflat > 3.0);
            let delay = |hz: f32| lflat + NAP as f32 * ap_delay(a, w(hz)) + lp_delay(sr, fc, w(hz));
            // The loop's n-th partial: where the total delay is n periods.
            let partial = |n: f32| {
                let mut x = n * f;
                for _ in 0..60 {
                    x = n * sr / delay(x);
                }
                x
            };
            let law = |n: f32| n * f / (1.0 + b).sqrt() * (1.0 + b * n * n).sqrt();
            // The fundamental in tune, the anchor partial on the law, the
            // ones below it sharp but not past it.
            assert!((1200.0 * (partial(1.0) / f).log2()).abs() < 0.05);
            let k = (600.0 / f).round().clamp(3.0, 16.0);
            let off = 1200.0 * (partial(k) / law(k)).log2();
            assert!(off.abs() < 1.0, "{f} Hz partial {k}: {off} cents");
            let n = (k / 2.0).round();
            let stretch = 1200.0 * (partial(n) / (n * f)).log2();
            let want = 1200.0 * (law(n) / (n * f)).log2();
            assert!(
                stretch > 0.25 * want && stretch < want * 1.6,
                "{f}: {stretch} {want}"
            );
        }
    }
}

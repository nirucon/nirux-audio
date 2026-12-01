//! The monitor section: what the listener hears after the master chain
//! and the meters. Nothing here reaches a render or a meter.
//!
//! The section is one 2 x 2 matrix with a gain folded in:
//!
//! ```text
//! out_l = a * L' + b * R'      L' = L or -L (polarity_l)
//! out_r = c * L' + d * R'      R' = R or -R (polarity_r)
//! ```
//!
//! Polarity is applied to the inputs, before the mode, so MONO with one
//! channel inverted plays (L - R) x 0.7071: the classic check of what a
//! polarity error does to the fold-down.
//!
//! The modes:
//!
//! * STEREO: L to the left, R to the right.
//! * MONO: the fold-down a mono listener hears, (L + R) x 0.7071 to both
//!   sides. The -3 dB pan law keeps the power of uncorrelated material
//!   (reverbs, wide guitars, noise) the same as in stereo, so the level
//!   does not jump when MONO is switched in, while material that is the
//!   same in both channels (the kick, the bass, the vocal) comes out 3 dB
//!   louder, as it does when a phone or a club system sums the channels.
//!   What MONO tells you is the balance a mono listener gets.
//! * MID: the mid of the M/S matrix, (L + R) / 2 to both sides. This is
//!   the M of mid-side processing at the level M/S tools use: centred
//!   material plays at its stereo level and the sides are removed. What
//!   MID tells you is what is in the centre; it is 3 dB quieter than MONO
//!   for everything.
//! * SIDE: (L - R) / 2 to both sides, the S of the M/S matrix (what the
//!   width controls act on; the centre is removed).
//! * SWAP: L and R exchanged.
//!
//! Every change (mode, polarity, dim, mute, volume) moves the four matrix
//! coefficients linearly to their new values over 20 ms. As the matrix is
//! linear, that is the same as a 20 ms crossfade from the old output to
//! the new one, and nothing clicks. `Monitor::process` never allocates,
//! locks or does I/O.
//!
//! ## Calibrated listening level
//!
//! The calibration follows the usual single-speaker procedure (as in Bob
//! Katz' K-System and the film standard): pink noise at `ref_dbfs` RMS is
//! played on ONE speaker at a time (`NoiseRoute::Left`, then `Right`),
//! with the monitor volume at 0 dB, and that speaker is set to read
//! `ref_spl` (C weighted, slow) at the listening position. The defaults
//! are -20 dBFS and 83 dB SPL. Both speakers playing uncorrelated noise
//! then measure 3 dB more.
//!
//! The link to program loudness: `PINK_LUFS` is the integrated loudness
//! (BS.1770, K weighted) of this module's pink noise at 0 dBFS RMS on both
//! channels, uncorrelated; it is measured in the tests (it is about
//! +2.6 LUFS: the K weighting's high shelf lifts the noise's top octaves
//! by 4 dB, its high-pass removes a little of the lowest octave, and the
//! two channels add 3 dB, minus the 0.691 dB of the standard). Program at
//! a loudness of `PINK_LUFS + ref_dbfs` therefore plays as loud (in the
//! BS.1770 sense) as both speakers with the calibration noise, at
//! `ref_spl + 3` dB SPL. This assumes that the program's spectrum is
//! weighted by the K curve about as the SPL meter's C curve weights pink
//! noise, which holds within a dB or two for full range music; it is an
//! estimate of the listening level, not a measurement.
use niruaudio::dsp::{db_to_gain, Noise};

/// What the monitor plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MonitorMode {
    #[default]
    Stereo,
    /// The fold-down, (L + R) x 0.7071 to both sides.
    Mono,
    /// (L - R) / 2 to both sides.
    Side,
    /// (L + R) / 2 to both sides.
    Mid,
    /// L and R exchanged.
    Swap,
}

/// The calibration of the listening level (see the module notes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    /// The RMS level of the calibration pink noise (dBFS).
    pub ref_dbfs: f32,
    /// The SPL one speaker measures at the listening position with that
    /// noise and the monitor volume at 0 dB (dB SPL, C weighted, slow).
    pub ref_spl: f32,
    /// The listening level to work at (dB SPL); 79 suits small rooms.
    pub target_spl: f32,
}

impl Default for Calibration {
    fn default() -> Self {
        Calibration {
            ref_dbfs: -20.0,
            ref_spl: 83.0,
            target_spl: 79.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorSettings {
    pub mode: MonitorMode,
    /// Invert the left input.
    pub polarity_l: bool,
    /// Invert the right input.
    pub polarity_r: bool,
    pub dim: bool,
    /// The dim level (dB, negative).
    pub dim_db: f32,
    pub mute: bool,
    /// The monitor volume (dB, 0 = calibrated).
    pub volume_db: f32,
    pub calibration: Calibration,
}

impl Default for MonitorSettings {
    fn default() -> Self {
        MonitorSettings {
            mode: MonitorMode::Stereo,
            polarity_l: false,
            polarity_r: false,
            dim: false,
            dim_db: -20.0,
            mute: false,
            volume_db: 0.0,
            calibration: Calibration::default(),
        }
    }
}

impl MonitorSettings {
    /// The overall gain: volume, dim and mute (linear).
    pub fn gain(&self) -> f32 {
        if self.mute {
            0.0
        } else {
            let dim = if self.dim { self.dim_db.min(0.0) } else { 0.0 };
            db_to_gain((self.volume_db + dim).clamp(-120.0, 24.0))
        }
    }

    /// The matrix [a, b, c, d] (see the module notes), gain included.
    pub fn matrix(&self) -> [f32; 4] {
        const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
        let m = match self.mode {
            MonitorMode::Stereo => [1.0, 0.0, 0.0, 1.0],
            MonitorMode::Mono => [H, H, H, H],
            MonitorMode::Mid => [0.5, 0.5, 0.5, 0.5],
            MonitorMode::Side => [0.5, -0.5, 0.5, -0.5],
            MonitorMode::Swap => [0.0, 1.0, 1.0, 0.0],
        };
        let pl = if self.polarity_l { -1.0 } else { 1.0 };
        let pr = if self.polarity_r { -1.0 } else { 1.0 };
        let g = self.gain();
        [m[0] * pl * g, m[1] * pr * g, m[2] * pl * g, m[3] * pr * g]
    }
}

/// The crossfade time of every change (s).
pub const RAMP_SECS: f32 = 0.020;

/// The monitor processor.
#[derive(Clone, Debug)]
pub struct Monitor {
    cur: [f32; 4],
    target: [f32; 4],
    step: [f32; 4],
    left: u32,
    len: u32,
}

impl Monitor {
    /// A monitor at a sample rate, starting at the default settings.
    pub fn new(rate: f32) -> Self {
        let m = MonitorSettings::default().matrix();
        Monitor {
            cur: m,
            target: m,
            step: [0.0; 4],
            left: 0,
            len: ((rate * RAMP_SECS).round() as u32).max(1),
        }
    }

    /// Jump to settings at once (no crossfade), e.g. before playback starts.
    pub fn reset(&mut self, s: &MonitorSettings) {
        let m = s.matrix();
        self.cur = m;
        self.target = m;
        self.left = 0;
    }

    /// True while a change is being crossfaded.
    pub fn is_ramping(&self) -> bool {
        self.left > 0
    }

    /// Process a block in place. Realtime safe.
    pub fn process(&mut self, s: &MonitorSettings, l: &mut [f32], r: &mut [f32]) {
        let t = s.matrix();
        if t != self.target {
            self.target = t;
            for k in 0..4 {
                self.step[k] = (t[k] - self.cur[k]) / self.len as f32;
            }
            self.left = self.len;
        }
        let n = l.len().min(r.len());
        let mut i = 0;
        while i < n && self.left > 0 {
            for k in 0..4 {
                self.cur[k] += self.step[k];
            }
            self.left -= 1;
            if self.left == 0 {
                self.cur = self.target;
            }
            let (x, y) = (l[i], r[i]);
            let c = self.cur;
            l[i] = c[0] * x + c[1] * y;
            r[i] = c[2] * x + c[3] * y;
            i += 1;
        }
        let c = self.cur;
        if c == [1.0, 0.0, 0.0, 1.0] {
            return;
        }
        for (x, y) in l[i..n].iter_mut().zip(r[i..n].iter_mut()) {
            let (a, b) = (*x, *y);
            *x = c[0] * a + c[1] * b;
            *y = c[2] * a + c[3] * b;
        }
    }
}

/// The integrated loudness (LUFS) of `PinkNoise` at 0 dBFS RMS on both
/// channels, uncorrelated (measured in the tests at 48 kHz).
pub const PINK_LUFS: f32 = 2.63;

/// The program loudness (LUFS) that plays as loud as both speakers with
/// the calibration noise.
fn ref_lufs(cal: &Calibration) -> f32 {
    PINK_LUFS + cal.ref_dbfs
}

/// The estimated listening level (dB SPL at the listening position, both
/// speakers) of program at a loudness (LUFS) with the monitor volume at
/// `volume_db`. One speaker measured `ref_spl` with the noise, so both
/// measure 3 dB more (uncorrelated noise adds in power).
pub fn spl_of(lufs: f32, cal: &Calibration, volume_db: f32) -> f32 {
    cal.ref_spl + 3.01 + (lufs - ref_lufs(cal)) + volume_db
}

/// The program loudness (LUFS) that plays at `target_spl` with the
/// monitor volume at `volume_db`: the marker on the loudness meters.
/// With the defaults (-20 dBFS = 83 dB SPL per speaker, target 79) at
/// 0 dB volume it is about -24.4 LUFS: a -14 LUFS master then plays at
/// about 89.4 dB SPL, and the volume should come down by 10.4 dB.
pub fn lufs_for_target(cal: &Calibration, volume_db: f32) -> f32 {
    cal.target_spl - cal.ref_spl - 3.01 + ref_lufs(cal) - volume_db
}

/// Where the calibration noise plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoiseRoute {
    /// Both speakers, uncorrelated (independent generators).
    #[default]
    Both,
    Left,
    Right,
}

/// One channel of pink noise: Paul Kellet's refined filter (seven
/// one-pole sections, within 0.05 dB of -3 dB/octave from about 10 Hz to
/// the top at 44.1 and 48 kHz; at higher rates the lowest octave sits a
/// little lower) on uniform white noise (xorshift).
#[derive(Clone, Copy, Debug)]
struct Pink {
    noise: Noise,
    b: [f32; 7],
}

impl Pink {
    fn new(seed: u32) -> Self {
        Pink {
            noise: Noise::new(seed),
            b: [0.0; 7],
        }
    }

    #[inline]
    fn next(&mut self) -> f32 {
        let w = self.noise.next();
        let b = &mut self.b;
        b[0] = 0.99886 * b[0] + w * 0.0555179;
        b[1] = 0.99332 * b[1] + w * 0.0750759;
        b[2] = 0.96900 * b[2] + w * 0.153852;
        b[3] = 0.86650 * b[3] + w * 0.3104856;
        b[4] = 0.55000 * b[4] + w * 0.5329522;
        b[5] = -0.7616 * b[5] - w * 0.0168980;
        let y = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
        b[6] = w * 0.115926;
        y
    }
}

/// The RMS of the Kellet filter's output for unit-variance white noise:
/// the root of the energy of its impulse response.
fn kellet_rms_per_unit() -> f64 {
    let poles = [0.99886f64, 0.99332, 0.96900, 0.86650, 0.55000, -0.7616];
    let gains = [
        0.0555179f64,
        0.0750759,
        0.153852,
        0.3104856,
        0.5329522,
        -0.0168980,
    ];
    let mut e = 0.0f64;
    let mut pw = [1.0f64; 6];
    for n in 0..60_000 {
        let mut h: f64 = (0..6).map(|k| gains[k] * pw[k]).sum();
        if n == 0 {
            h += 0.5362;
        } else if n == 1 {
            h += 0.115926;
        }
        e += h * h;
        for k in 0..6 {
            pw[k] *= poles[k];
        }
    }
    e.sqrt()
}

/// Seeded pink noise for calibration at an RMS level per channel; the
/// two channels are independent (uncorrelated), as the single-speaker
/// procedure and the K-System expect. Realtime safe.
#[derive(Clone, Copy, Debug)]
pub struct PinkNoise {
    ch: [Pink; 2],
    gain: f32,
    pub route: NoiseRoute,
}

impl PinkNoise {
    /// Pink noise at `rms_dbfs` RMS (per channel).
    pub fn new(seed: u32, rms_dbfs: f32) -> Self {
        let mut p = PinkNoise {
            ch: [
                Pink::new(seed),
                Pink::new(seed.wrapping_mul(0x9E37_79B9).wrapping_add(0x7F4A_7C15)),
            ],
            gain: 0.0,
            route: NoiseRoute::Both,
        };
        p.set_level(rms_dbfs);
        p
    }

    /// Set the RMS level (dBFS per channel).
    pub fn set_level(&mut self, rms_dbfs: f32) {
        // Uniform white noise in -1..1 has variance 1/3.
        let rms = kellet_rms_per_unit() / 3f64.sqrt();
        self.gain = (db_to_gain(rms_dbfs) as f64 / rms) as f32;
    }

    /// Fill a block (the unrouted channel gets silence; both generators
    /// keep running so switching the route does not restart the noise).
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let (gl, gr) = match self.route {
            NoiseRoute::Both => (self.gain, self.gain),
            NoiseRoute::Left => (self.gain, 0.0),
            NoiseRoute::Right => (0.0, self.gain),
        };
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            *a = self.ch[0].next() * gl;
            *b = self.ch[1].next() * gr;
        }
    }
}

// ---------------------------------------------------------------- sim

/// Listening simulations: rough models of small playback systems, for
/// the monitor only (never rendered, never metered). They are
/// approximations from published and typical responses (a phone's small
/// speaker, laptop speakers, a car cabin, earbuds, a small Bluetooth
/// speaker), meant to answer "does the bass line survive, is the vocal
/// or the lead still there, is it harsh", not to imitate a product.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListenSim {
    #[default]
    Off,
    Phone,
    Laptop,
    Car,
    Earbuds,
    Speaker,
}

impl ListenSim {
    pub const ALL: [ListenSim; 6] = [
        ListenSim::Off,
        ListenSim::Phone,
        ListenSim::Laptop,
        ListenSim::Car,
        ListenSim::Earbuds,
        ListenSim::Speaker,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ListenSim::Off => "OFF",
            ListenSim::Phone => "PHONE",
            ListenSim::Laptop => "LAPTOP",
            ListenSim::Car => "CAR",
            ListenSim::Earbuds => "EARBUDS",
            ListenSim::Speaker => "BT SPEAKER",
        }
    }

    pub fn from_index(i: u32) -> ListenSim {
        ListenSim::ALL[(i as usize).min(5)]
    }

    /// Whether it sums to mono (single small speakers).
    pub fn mono(self) -> bool {
        matches!(self, ListenSim::Phone | ListenSim::Speaker)
    }

    /// The sections: (kind, Hz, Q, dB) with kind 0 high-pass, 1 low-pass,
    /// 2 bell, 3 low shelf, 4 high shelf.
    fn sections(self) -> &'static [(u8, f32, f32, f32)] {
        match self {
            ListenSim::Off => &[],
            // A phone speaker: almost nothing below 400 Hz, a presence
            // peak, rolled off above 10 kHz.
            ListenSim::Phone => &[
                (0, 380.0, 0.9, 0.0),
                (0, 380.0, 0.6, 0.0),
                (2, 2500.0, 1.2, 5.0),
                (2, 900.0, 1.0, 2.0),
                (1, 10000.0, 0.7, 0.0),
            ],
            // Laptop speakers: a little more low end, a boxy mid, a hard
            // top around 5 kHz.
            ListenSim::Laptop => &[
                (0, 180.0, 0.9, 0.0),
                (0, 180.0, 0.6, 0.0),
                (2, 600.0, 1.2, 3.0),
                (2, 4500.0, 1.5, 4.0),
                (1, 14000.0, 0.7, 0.0),
            ],
            // A car: cabin gain in the low end, a dip in the low mids from
            // the seating position, road noise masking the top.
            ListenSim::Car => &[
                (0, 30.0, 0.7, 0.0),
                (3, 80.0, 0.7, 6.0),
                (2, 250.0, 1.0, -3.0),
                (4, 8000.0, 0.7, -4.0),
            ],
            // Earbuds: a bass lift, a bright 3 kHz, a dark top.
            ListenSim::Earbuds => &[
                (0, 25.0, 0.7, 0.0),
                (3, 120.0, 0.7, 4.0),
                (2, 3200.0, 1.5, 4.0),
                (4, 10000.0, 0.7, -5.0),
            ],
            // A small Bluetooth speaker: a port bump at 120 Hz over a
            // steep cut below it, mono, a soft top.
            ListenSim::Speaker => &[
                (0, 90.0, 0.9, 0.0),
                (0, 90.0, 0.6, 0.0),
                (2, 130.0, 1.4, 5.0),
                (2, 2000.0, 1.0, 2.0),
                (1, 12000.0, 0.7, 0.0),
            ],
        }
    }

    /// The model's magnitude at `f` (dB), for the tests and the label.
    pub fn response_db(self, sr: f32, f: f32) -> f32 {
        let mut m = 1.0f64;
        for c in design_sim(self, sr).iter().take(SIM_SECTIONS) {
            m *= c.mag2(sr, f);
        }
        (10.0 * m.max(1e-30).log10()) as f32
    }
}

const SIM_SECTIONS: usize = 5;

fn design_sim(s: ListenSim, sr: f32) -> [crate::filters::Coefs; SIM_SECTIONS] {
    use crate::filters::Coefs;
    let mut c = [Coefs::IDENTITY; SIM_SECTIONS];
    for (k, &(kind, f, q, db)) in s.sections().iter().enumerate().take(SIM_SECTIONS) {
        let f = f.min(sr * 0.45);
        c[k] = match kind {
            0 => Coefs::high_pass(sr, f, q as f64),
            1 => Coefs::low_pass(sr, f, q as f64),
            2 => crate::blocks::peaking(sr, f, q, db),
            3 => Coefs::low_shelf(sr, f, q, db),
            _ => Coefs::high_shelf(sr, f, q, db),
        };
    }
    c
}

/// The simulation as the audio thread runs it: filters designed when the
/// model changes (no allocation), the switch crossfaded over 30 ms.
pub struct SimFilter {
    sr: f32,
    cur: ListenSim,
    s: [[crate::filters::Section; SIM_SECTIONS]; 2],
    /// The crossfade: from the old output (dry or the old model) to the new.
    fade: f32,
    step: f32,
    gain: f32,
}

impl SimFilter {
    pub fn new(sr: f32) -> Self {
        SimFilter {
            sr,
            cur: ListenSim::Off,
            s: Default::default(),
            fade: 1.0,
            step: 1.0 / (0.030 * sr).max(1.0),
            gain: 1.0,
        }
    }

    pub fn current(&self) -> ListenSim {
        self.cur
    }

    /// Process in place. Realtime safe.
    pub fn process(&mut self, sim: ListenSim, l: &mut [f32], r: &mut [f32]) {
        if sim != self.cur {
            self.cur = sim;
            let c = design_sim(sim, self.sr);
            for ch in self.s.iter_mut() {
                for (sec, c) in ch.iter_mut().zip(c.iter()) {
                    sec.c = *c;
                    sec.reset();
                }
            }
            // The models take some level away: about as loud as before.
            self.gain = db_to_gain(match sim {
                ListenSim::Phone => 4.0,
                ListenSim::Laptop => 2.0,
                ListenSim::Speaker => 1.0,
                ListenSim::Car => -1.0,
                ListenSim::Earbuds => -1.0,
                ListenSim::Off => 0.0,
            });
            self.fade = 0.0;
        }
        if self.cur == ListenSim::Off && self.fade >= 1.0 {
            return;
        }
        let mono = self.cur.mono();
        let n = l.len().min(r.len());
        for i in 0..n {
            let (x, y) = (l[i], r[i]);
            let (a, b) = if mono {
                let m = (x + y) as f64 * 0.5;
                (m, m)
            } else {
                (x as f64, y as f64)
            };
            let mut fa = a;
            let mut fb = b;
            if self.cur != ListenSim::Off {
                fa = crate::filters::cascade(&mut self.s[0], fa) * self.gain as f64;
                fb = if mono {
                    fa
                } else {
                    crate::filters::cascade(&mut self.s[1], fb) * self.gain as f64
                };
            }
            if self.fade < 1.0 {
                self.fade = (self.fade + self.step).min(1.0);
                let t = self.fade as f64;
                l[i] = (x as f64 * (1.0 - t) + fa * t) as f32;
                r[i] = (y as f64 * (1.0 - t) + fb * t) as f32;
            } else {
                l[i] = fa as f32;
                r[i] = fb as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    fn settle(m: &mut Monitor, s: &MonitorSettings, l: f32, r: f32) -> (f32, f32) {
        let mut a = vec![l; 4800];
        let mut b = vec![r; 4800];
        m.process(s, &mut a, &mut b);
        (a[4799], b[4799])
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn monitor_modes_give_their_matrix() {
        let (l, r) = (0.6f32, 0.2f32);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let cases = [
            (MonitorMode::Stereo, (l, r)),
            (MonitorMode::Mono, ((l + r) * h, (l + r) * h)),
            (MonitorMode::Mid, ((l + r) / 2.0, (l + r) / 2.0)),
            (MonitorMode::Side, ((l - r) / 2.0, (l - r) / 2.0)),
            (MonitorMode::Swap, (r, l)),
        ];
        for (mode, want) in cases {
            let mut m = Monitor::new(SR);
            let s = MonitorSettings {
                mode,
                ..Default::default()
            };
            let got = settle(&mut m, &s, l, r);
            assert!(
                close(got.0, want.0) && close(got.1, want.1),
                "{mode:?}: {got:?}"
            );
        }
    }

    #[test]
    fn monitor_mono_keeps_uncorrelated_power_and_mid_is_3db_lower() {
        let mut nz = Noise::new(7);
        let n = 96000;
        let l: Vec<f32> = (0..n).map(|_| nz.next()).collect();
        let r: Vec<f32> = (0..n).map(|_| nz.next()).collect();
        let ms = |v: &[f32]| v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len() as f64;
        let run = |mode| {
            let mut m = Monitor::new(SR);
            let s = MonitorSettings {
                mode,
                ..Default::default()
            };
            m.reset(&s);
            let (mut a, mut b) = (l.clone(), r.clone());
            m.process(&s, &mut a, &mut b);
            10.0 * (ms(&a) / ms(&l)).log10()
        };
        let mono = run(MonitorMode::Mono);
        let mid = run(MonitorMode::Mid);
        assert!(mono.abs() < 0.1, "mono {mono}");
        assert!((mid - mono + 3.01).abs() < 0.1, "mid {mid}");
    }

    #[test]
    fn monitor_polarity_applies_before_the_mode() {
        let mut m = Monitor::new(SR);
        let s = MonitorSettings {
            polarity_l: true,
            ..Default::default()
        };
        let got = settle(&mut m, &s, 0.5, 0.25);
        assert!(close(got.0, -0.5) && close(got.1, 0.25));
        let s = MonitorSettings {
            mode: MonitorMode::Mono,
            polarity_r: true,
            ..Default::default()
        };
        let got = settle(&mut m, &s, 0.5, 0.5);
        assert!(close(got.0, 0.0) && close(got.1, 0.0), "{got:?}");
        let s = MonitorSettings {
            mode: MonitorMode::Swap,
            polarity_l: true,
            ..Default::default()
        };
        let got = settle(&mut m, &s, 0.5, 0.25);
        assert!(close(got.0, 0.25) && close(got.1, -0.5), "{got:?}");
    }

    #[test]
    fn monitor_dim_mute_and_volume_levels() {
        let mut m = Monitor::new(SR);
        let mut s = MonitorSettings {
            dim: true,
            ..Default::default()
        };
        let got = settle(&mut m, &s, 1.0, 1.0);
        assert!(close(got.0, 0.1), "{got:?}");
        s.dim_db = -12.0;
        let got = settle(&mut m, &s, 1.0, 1.0);
        assert!(close(got.0, db_to_gain(-12.0)));
        s.dim = false;
        s.volume_db = -6.0;
        let got = settle(&mut m, &s, 1.0, 1.0);
        assert!(close(got.1, db_to_gain(-6.0)));
        s.mute = true;
        let got = settle(&mut m, &s, 1.0, 1.0);
        assert_eq!(got, (0.0, 0.0));
        s.mute = false;
        let got = settle(&mut m, &s, 1.0, 1.0);
        assert!(close(got.1, db_to_gain(-6.0)));
    }

    #[test]
    fn monitor_switching_is_click_free() {
        // A steady input: every output step comes from the crossfade.
        // From +1 to -1 (polarity) over 20 ms at 48 kHz is 2 / 960 a
        // sample; nothing may move faster than that.
        let bound = 2.0 / (SR * RAMP_SECS) + 1e-5;
        let mut m = Monitor::new(SR);
        let mut s = MonitorSettings::default();
        let mut prev = (0.8f32, -0.6f32);
        type Change = Box<dyn Fn(&mut MonitorSettings)>;
        let changes: Vec<Change> = vec![
            Box::new(|s| s.mode = MonitorMode::Mono),
            Box::new(|s| s.mode = MonitorMode::Side),
            Box::new(|s| s.mode = MonitorMode::Swap),
            Box::new(|s| s.polarity_l = true),
            Box::new(|s| s.mute = true),
            Box::new(|s| s.mute = false),
            Box::new(|s| s.dim = true),
            Box::new(|s| s.volume_db = 6.0),
            Box::new(|s| s.mode = MonitorMode::Stereo),
        ];
        let mut worst = 0.0f32;
        for (k, ch) in changes.iter().enumerate() {
            ch(&mut s);
            // Small blocks, and a change in the middle of a ramp too.
            for blk in 0..(if k % 2 == 0 { 20 } else { 3 }) {
                let len = 64 + blk % 3;
                let mut a = vec![0.8f32; len];
                let mut b = vec![-0.6f32; len];
                m.process(&s, &mut a, &mut b);
                for i in 0..len {
                    worst = worst.max((a[i] - prev.0).abs()).max((b[i] - prev.1).abs());
                    prev = (a[i], b[i]);
                }
            }
        }
        // Volume +6 dB scales the steps by 2.
        assert!(worst <= 2.0 * bound, "step {worst} vs {bound}");
        assert!(worst > 0.0);
    }

    #[test]
    fn monitor_spl_maths() {
        let cal = Calibration::default();
        // Both speakers with the calibration noise: ref_spl + 3.
        let both = spl_of(PINK_LUFS + cal.ref_dbfs, &cal, 0.0);
        assert!((both - 86.01).abs() < 1e-3, "{both}");
        // The marker plays at the target, at any volume.
        for vol in [-12.0f32, 0.0, 4.5] {
            let m = lufs_for_target(&cal, vol);
            assert!((spl_of(m, &cal, vol) - cal.target_spl).abs() < 1e-3);
        }
        // Turning the volume down raises the marker by as much.
        assert!((lufs_for_target(&cal, -10.0) - lufs_for_target(&cal, 0.0) - 10.0).abs() < 1e-4);
        let m0 = lufs_for_target(&cal, 0.0);
        assert!((m0 + 24.38).abs() < 0.01, "{m0}");
    }

    #[test]
    fn monitor_pink_noise_level_loudness_and_slope() {
        let n = (SR * 20.0) as usize;
        let mut p = PinkNoise::new(0xC0FFEE, -20.0);
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        p.process(&mut l, &mut r);
        let rms = |v: &[f32]| {
            10.0 * (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len() as f64).log10()
        };
        for v in [&l, &r] {
            assert!((rms(v) + 20.0).abs() < 0.5, "rms {}", rms(v));
        }
        // Uncorrelated.
        let c: f64 = l.iter().zip(&r).map(|(a, b)| (*a * *b) as f64).sum::<f64>()
            / (l.iter().map(|a| (*a as f64).powi(2)).sum::<f64>());
        assert!(c.abs() < 0.02, "corr {c}");
        // The loudness offset the SPL maths uses.
        let lufs = crate::offline::integrated(&l, &r, SR as u32);
        assert!((lufs - (PINK_LUFS - 20.0)).abs() < 0.2, "lufs {lufs}");
        // Pink: equal energy per 1/3 octave (that is -3 dB/octave in
        // power per Hz), measured with the analysis' 1/3 octave bands.
        let a = crate::analysis::analyze(&l, &r, SR as u32);
        let pts: Vec<(f64, f64)> = a
            .spectrum
            .iter()
            .filter(|(f, _)| (40.0..=16000.0).contains(f))
            .map(|(f, d)| ((*f as f64).log2(), *d as f64))
            .collect();
        let nn = pts.len() as f64;
        let mx = pts.iter().map(|p| p.0).sum::<f64>() / nn;
        let my = pts.iter().map(|p| p.1).sum::<f64>() / nn;
        let slope = pts.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>()
            / pts.iter().map(|p| (p.0 - mx).powi(2)).sum::<f64>();
        // Per band: 0 dB/octave; per Hz: slope - 3.
        assert!(slope.abs() < 0.25, "band slope {slope} dB/oct");
        for (x, y) in &pts {
            let fit = my + slope * (x - mx);
            assert!((y - fit).abs() < 1.0, "band {} {y} vs {fit}", x.exp2());
        }
        // Routing one speaker silences the other.
        p.route = NoiseRoute::Left;
        let mut a2 = vec![0.0f32; 512];
        let mut b2 = vec![1.0f32; 512];
        p.process(&mut a2, &mut b2);
        assert!(b2.iter().all(|v| *v == 0.0) && a2.iter().any(|v| *v != 0.0));
    }

    #[test]
    fn listening_simulations_shape_the_sound() {
        let sr = 48000.0;
        // The phone loses the bass, keeps the presence.
        assert!(ListenSim::Phone.response_db(sr, 60.0) < -20.0);
        assert!(ListenSim::Phone.response_db(sr, 2500.0) > 3.0);
        assert!(ListenSim::Laptop.response_db(sr, 60.0) < -10.0);
        assert!(ListenSim::Car.response_db(sr, 60.0) > 3.0);
        assert!(ListenSim::Car.response_db(sr, 12000.0) < -2.0);
        assert!(ListenSim::Earbuds.response_db(sr, 100.0) > 2.0);
        assert!(ListenSim::Speaker.response_db(sr, 40.0) < -10.0);
        assert!(ListenSim::Speaker.response_db(sr, 130.0) > 0.0);
        assert!(ListenSim::Off.response_db(sr, 1000.0).abs() < 1e-6);
        assert!(ListenSim::Phone.mono() && !ListenSim::Car.mono());
        for (k, s) in ListenSim::ALL.iter().enumerate() {
            assert_eq!(ListenSim::from_index(k as u32), *s);
            assert!(!s.name().is_empty());
        }
        // Off is a pure pass; a switch is crossfaded and stays bounded.
        let mut f = SimFilter::new(sr);
        let x: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        f.process(ListenSim::Off, &mut l, &mut r);
        assert_eq!(l, x);
        let (mut l, mut r) = (x.clone(), x.clone());
        f.process(ListenSim::Phone, &mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite() && v.abs() < 2.0));
        assert_eq!(l, r);
        // The first sample is still the dry one (a crossfade, no click).
        assert!((l[0] - x[0]).abs() < 0.01);
        let (mut l, mut r) = (x.clone(), x.clone());
        f.process(ListenSim::Off, &mut l, &mut r);
        let (mut l, mut r) = (x.clone(), x.clone());
        f.process(ListenSim::Off, &mut l, &mut r);
        assert_eq!(l, x);
    }
}

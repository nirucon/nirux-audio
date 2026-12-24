//! 1.6.1 outs: what only the listener hears, after the mix: the cue
//! (headphone) mixes' buffers and the monitor section (MONO, DIM, MUTE,
//! speaker sets with their trims, the PHONE check), and the master's
//! stereo correlation. Nothing here reaches an export, a render or a
//! freeze: offline engines never get a monitor command, and the monitor
//! works on the device outputs after the master's meters and taps.
//!
//! With the monitor neutral (`Monitor::neutral` and every ramp at rest)
//! the device outputs are left exactly as they were.
use super::program::BLOCK;
use crate::cues::MAX_CUES;
use niruio::audio::MAX_BLOCK;

/// The monitor controls (from the control thread).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorCmd {
    pub mono: bool,
    pub dim: bool,
    pub mute: bool,
    pub phone: bool,
    /// The speaker set: 0 A (the main outputs), 1 B, 2 C.
    pub speaker: u8,
    /// DIM's gain (linear).
    pub dim_gain: f32,
    /// Each speaker set's calibration trim (linear).
    pub trims: [f32; 3],
}

impl Default for MonitorCmd {
    fn default() -> Self {
        MonitorCmd {
            mono: false,
            dim: false,
            mute: false,
            phone: false,
            speaker: 0,
            dim_gain: 0.1,
            trims: [1.0; 3],
        }
    }
}

impl MonitorCmd {
    /// Nothing to do: the outputs stay as the mix left them.
    pub fn neutral(&self) -> bool {
        !self.mono
            && !self.dim
            && !self.mute
            && !self.phone
            && self.speaker == 0
            && self.trims[0] == 1.0
    }
}

/// A biquad (RBJ), transposed direct form II.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn new(kind: u8, f: f32, q: f32, gain_db: f32, rate: f32) -> Biquad {
        let w = std::f32::consts::TAU * (f / rate).min(0.49);
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        let a = 10f32.powf(gain_db / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            // High pass.
            0 => (
                (1.0 + c) / 2.0,
                -(1.0 + c),
                (1.0 + c) / 2.0,
                1.0 + alpha,
                -2.0 * c,
                1.0 - alpha,
            ),
            // Low pass.
            1 => (
                (1.0 - c) / 2.0,
                1.0 - c,
                (1.0 - c) / 2.0,
                1.0 + alpha,
                -2.0 * c,
                1.0 - alpha,
            ),
            // Peak.
            _ => (
                1.0 + alpha * a,
                -2.0 * c,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * c,
                1.0 - alpha / a,
            ),
        };
        Biquad {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// The PHONE check: a small speaker in mono, about 300 Hz to 3.4 kHz
/// with a little push where such speakers ring.
#[derive(Clone, Copy)]
pub struct Phone {
    hp: [Biquad; 2],
    lp: [Biquad; 2],
    peak: Biquad,
}

impl Phone {
    pub fn new(rate: f32) -> Phone {
        let q = [0.541, 1.307]; // fourth-order Butterworth sections
        Phone {
            hp: [
                Biquad::new(0, 300.0, q[0], 0.0, rate),
                Biquad::new(0, 300.0, q[1], 0.0, rate),
            ],
            lp: [
                Biquad::new(1, 3400.0, q[0], 0.0, rate),
                Biquad::new(1, 3400.0, q[1], 0.0, rate),
            ],
            peak: Biquad::new(2, 1500.0, 1.0, 4.0, rate),
        }
    }

    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let mut y = x;
        for b in self.hp.iter_mut().chain(self.lp.iter_mut()) {
            y = b.run(y);
        }
        self.peak.run(y)
    }

    fn reset(&mut self) {
        for b in self.hp.iter_mut().chain(self.lp.iter_mut()) {
            b.reset();
        }
        self.peak.reset();
    }
}

/// The master's stereo correlation, smoothed over about 300 ms: 1 mono,
/// 0 wide, below 0 out of phase (it will cancel in mono).
#[derive(Clone, Copy, Default)]
pub struct Corr {
    xy: f64,
    xx: f64,
    yy: f64,
}

impl Corr {
    /// Feed a block; the correlation, or None while it is too quiet.
    pub fn push(&mut self, l: &[f32], r: &[f32], rate: f32) -> Option<f32> {
        let (mut xy, mut xx, mut yy) = (0.0f32, 0.0f32, 0.0f32);
        for (a, b) in l.iter().zip(r.iter()) {
            xy += a * b;
            xx += a * a;
            yy += b * b;
        }
        let k = 1.0 - (-(l.len() as f64) / (0.3 * rate as f64)).exp();
        self.xy += (xy as f64 - self.xy) * k;
        self.xx += (xx as f64 - self.xx) * k;
        self.yy += (yy as f64 - self.yy) * k;
        // About -70 dBFS over a block of 256.
        let e = self.xx * self.yy;
        (e > 1e-10).then(|| (self.xy / e.sqrt()).clamp(-1.0, 1.0) as f32)
    }
}

/// The audio thread's side of the cue mixes and the monitor.
pub struct Studio {
    pub cmd: MonitorCmd,
    rate: f32,
    /// The gain heard now (mute, dim and the speaker's trim, smoothed).
    g: f32,
    /// MONO and PHONE crossfades (0..1).
    mono_x: f32,
    phone_x: f32,
    /// The speaker set playing and its fade (a change fades out, then in).
    spk: u8,
    spk_g: f32,
    phone: Phone,
    pub corr: Corr,
    /// The cue mixes of one slice (`BLOCK`), summed by `mix_track`.
    pub mix: Box<[[Vec<f32>; 2]; MAX_CUES]>,
    /// CUE 2 to 4 for a whole device block (`MAX_BLOCK`).
    pub out: Box<[[Vec<f32>; 2]; MAX_CUES - 1]>,
    /// Where the slice being run starts in the device block.
    pub at: usize,
    /// The cues that played in the last slice.
    pub on: [bool; MAX_CUES],
}

impl Studio {
    pub fn new(rate: f32) -> Box<Studio> {
        let pair = |n: usize| [vec![0.0f32; n], vec![0.0f32; n]];
        Box::new(Studio {
            cmd: MonitorCmd::default(),
            rate,
            g: 1.0,
            mono_x: 0.0,
            phone_x: 0.0,
            spk: 0,
            spk_g: 1.0,
            phone: Phone::new(rate),
            corr: Corr::default(),
            mix: Box::new(std::array::from_fn(|_| pair(BLOCK))),
            out: Box::new(std::array::from_fn(|_| pair(MAX_BLOCK))),
            at: 0,
            on: [false; MAX_CUES],
        })
    }

    /// The monitor has nothing to do (and nothing is fading).
    pub fn at_rest(&self) -> bool {
        self.cmd.neutral()
            && self.g == 1.0
            && self.mono_x == 0.0
            && self.phone_x == 0.0
            && self.spk == 0
            && self.spk_g == 1.0
    }

    /// The monitor on the main outputs (in place); speakers B and C are
    /// `b` and `c` (the device's aux pairs, zeroed by the device; None
    /// when not there: those speakers stay silent).
    pub fn monitor<'a>(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        mut b: Option<(&'a mut [f32], &'a mut [f32])>,
        mut c: Option<(&'a mut [f32], &'a mut [f32])>,
    ) {
        let cmd = self.cmd;
        let to = cmd.speaker.min(2);
        let target = if cmd.mute {
            0.0
        } else if cmd.dim {
            cmd.dim_gain
        } else {
            1.0
        };
        let smooth = 1.0 - (-1.0 / (0.01 * self.rate)).exp();
        let step = 1.0 / (0.01 * self.rate);
        let mono_to = if cmd.mono || cmd.phone { 1.0 } else { 0.0 };
        let phone_to = if cmd.phone { 1.0 } else { 0.0 };
        if self.phone_x == 0.0 && cmd.phone {
            self.phone.reset();
        }
        let n = l.len().min(r.len());
        for k in 0..n {
            // The speaker set: fade out, switch, fade in.
            if self.spk != to {
                self.spk_g -= step;
                if self.spk_g <= 0.0 {
                    self.spk_g = 0.0;
                    self.spk = to;
                }
            } else if self.spk_g < 1.0 {
                self.spk_g = (self.spk_g + step).min(1.0);
            }
            let want = target * cmd.trims[self.spk as usize];
            // One pole, then exactly there (f32 would stall short of it:
            // the last step is under -80 dB).
            self.g += (want - self.g) * smooth;
            if (self.g - want).abs() < 1e-4 * want.max(1e-3) {
                self.g = want;
            }
            self.mono_x = approach(self.mono_x, mono_to, step);
            self.phone_x = approach(self.phone_x, phone_to, step);
            let (mut a, mut z) = (l[k], r[k]);
            if self.mono_x > 0.0 || self.phone_x > 0.0 {
                let m = 0.5 * (a + z);
                a += (m - a) * self.mono_x;
                z += (m - z) * self.mono_x;
                if self.phone_x > 0.0 {
                    let p = self.phone.run(m);
                    a += (p - a) * self.phone_x;
                    z += (p - z) * self.phone_x;
                }
            }
            let g = self.g * self.spk_g;
            let (a, z) = (a * g, z * g);
            match self.spk {
                0 => {
                    l[k] = a;
                    r[k] = z;
                }
                s => {
                    l[k] = 0.0;
                    r[k] = 0.0;
                    let pair = if s == 1 { b.as_mut() } else { c.as_mut() };
                    if let Some((x, y)) = pair {
                        if let (Some(x), Some(y)) = (x.get_mut(k), y.get_mut(k)) {
                            *x = a;
                            *y = z;
                        }
                    }
                }
            }
        }
    }
}

#[inline]
fn approach(x: f32, to: f32, step: f32) -> f32 {
    if x < to {
        (x + step).min(to)
    } else if x > to {
        (x - step).max(to)
    } else {
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(st: &mut Studio, n: usize, l: f32, r: f32) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) {
        let (mut a, mut b) = (vec![l; n], vec![r; n]);
        let (mut x, mut y) = (vec![0.0; n], vec![0.0; n]);
        st.monitor(&mut a, &mut b, Some((&mut x, &mut y)), None);
        (a, b, x, y)
    }

    #[test]
    fn neutral_leaves_the_outputs_alone() {
        let st = Studio::new(48_000.0);
        assert!(st.at_rest());
    }

    #[test]
    fn dim_is_exactly_minus_twenty_db_once_settled() {
        let mut st = Studio::new(48_000.0);
        st.cmd.dim = true;
        st.cmd.dim_gain = crate::model::db_to_gain(-20.0);
        let (a, ..) = run(&mut st, 48_000, 0.5, 0.5);
        let g = a[47_999] / 0.5;
        assert!((20.0 * g.log10() + 20.0).abs() < 1e-3, "{g}");
        // Smoothly: no step on the first sample.
        assert!(a[0] > 0.49);
    }

    #[test]
    fn mono_sums_the_two_sides() {
        let mut st = Studio::new(48_000.0);
        st.cmd.mono = true;
        let (a, b, ..) = run(&mut st, 4800, 1.0, -1.0);
        assert!(a[4799].abs() < 1e-6 && b[4799].abs() < 1e-6);
        let (a, b, ..) = run(&mut st, 480, 0.8, 0.2);
        assert!((a[479] - 0.5).abs() < 1e-6 && (b[479] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn speakers_switch_with_their_trim() {
        let mut st = Studio::new(48_000.0);
        st.cmd.speaker = 1;
        st.cmd.trims = [1.0, crate::model::db_to_gain(-6.0), 1.0];
        let (a, _, x, y) = run(&mut st, 48_000, 0.5, 0.25);
        assert_eq!(a[47_999], 0.0);
        let want = 0.5 * crate::model::db_to_gain(-6.0);
        assert!((x[47_999] - want).abs() < 1e-5, "{}", x[47_999]);
        assert!((y[47_999] - want / 2.0).abs() < 1e-5);
        // Back to A: the main outputs again, at unity.
        st.cmd.speaker = 0;
        st.cmd.trims[1] = 1.0;
        let (a, _, x, _) = run(&mut st, 48_000, 0.5, 0.25);
        assert!((a[47_999] - 0.5).abs() < 1e-6);
        assert_eq!(x[47_999], 0.0);
        assert!(st.at_rest());
    }

    #[test]
    fn phone_keeps_the_middle_and_drops_the_lows_and_highs() {
        let rate = 48_000.0;
        let level = |f: f32| {
            let mut ph = Phone::new(rate);
            let mut pk = 0.0f32;
            for k in 0..48_000 {
                let x = (std::f32::consts::TAU * f * k as f32 / rate).sin();
                let y = ph.run(x);
                if k > 24_000 {
                    pk = pk.max(y.abs());
                }
            }
            20.0 * pk.log10()
        };
        let (lo, mid, hi) = (level(60.0), level(1000.0), level(12_000.0));
        assert!(mid > -3.0 && mid < 5.0, "{mid}");
        assert!(lo < mid - 30.0, "{lo}");
        assert!(hi < mid - 30.0, "{hi}");
    }

    #[test]
    fn correlation_reads_mono_wide_and_inverted() {
        let s: Vec<f32> = (0..4800).map(|k| (k as f32 * 0.05).sin()).collect();
        let c: Vec<f32> = (0..4800).map(|k| (k as f32 * 0.05).cos()).collect();
        let inv: Vec<f32> = s.iter().map(|x| -x).collect();
        let read = |a: &[f32], b: &[f32]| {
            let mut m = Corr::default();
            let mut v = None;
            for _ in 0..20 {
                v = m.push(a, b, 48_000.0);
            }
            v.unwrap()
        };
        assert!(read(&s, &s) > 0.99);
        assert!(read(&s, &c).abs() < 0.05);
        assert!(read(&s, &inv) < -0.99);
        assert_eq!(Corr::default().push(&[0.0; 64], &[0.0; 64], 48_000.0), None);
    }
}

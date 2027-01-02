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
use crate::outs::Listen;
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
    /// 1.20 listen: the LISTEN mode and the band solo's crossovers (Hz).
    pub listen: Listen,
    pub xover: [f32; 2],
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
            listen: Listen::Off,
            xover: crate::outs::XOVER,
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
            && self.listen == Listen::Off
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

/// 1.20 listen: headphone crossfeed after Bauer (the bs2b filters, its
/// default of 700 Hz and 4.5 dB): each ear gets the other side low passed
/// and lower, and its own side with the highs a little lifted so the sum
/// stays flat.
#[derive(Clone, Copy, Default)]
pub struct Crossfeed {
    a0_lo: f32,
    b1_lo: f32,
    a0_hi: f32,
    a1_hi: f32,
    b1_hi: f32,
    lo: [f32; 2],
    hi: [f32; 2],
    asis: [f32; 2],
}

impl Crossfeed {
    pub fn new(rate: f32) -> Crossfeed {
        let (fc, feed) = (700.0f32, 4.5f32);
        let gb_lo = feed * -5.0 / 6.0 - 3.0;
        let gb_hi = feed / 6.0 - 3.0;
        let g_lo = 10f32.powf(gb_lo / 20.0);
        let g_hi = 1.0 - 10f32.powf(gb_hi / 20.0);
        let fc_hi = fc * 2f32.powf((gb_lo - 20.0 * g_hi.log10()) / 12.0);
        let x = (-std::f32::consts::TAU * fc / rate).exp();
        let y = (-std::f32::consts::TAU * fc_hi / rate).exp();
        Crossfeed {
            a0_lo: g_lo * (1.0 - x),
            b1_lo: x,
            a0_hi: 1.0 - g_hi * (1.0 - y),
            a1_hi: -y,
            b1_hi: y,
            ..Crossfeed::default()
        }
    }

    #[inline]
    pub fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        for (c, x) in [l, r].into_iter().enumerate() {
            self.lo[c] = self.a0_lo * x + self.b1_lo * self.lo[c];
            self.hi[c] = self.a0_hi * x + self.a1_hi * self.asis[c] + self.b1_hi * self.hi[c];
            self.asis[c] = x;
        }
        (self.hi[0] + self.lo[1], self.hi[1] + self.lo[0])
    }
}

/// 1.20 listen: the filters of one LISTEN mode (set while it is silent,
/// between the fade out and the fade in).
#[derive(Clone, Copy)]
pub struct ListenDsp {
    f: [[Biquad; 6]; 2],
    n: usize,
    /// How wide the image stays (1 as mixed, 0 mono).
    width: f32,
    xf: Crossfeed,
    rate: f32,
}

impl ListenDsp {
    pub fn new(rate: f32) -> ListenDsp {
        ListenDsp {
            f: [[Biquad::default(); 6]; 2],
            n: 0,
            width: 1.0,
            xf: Crossfeed::new(rate),
            rate,
        }
    }

    /// Set up `mode` (crossovers `xo`, Hz), its state cleared.
    pub fn set(&mut self, mode: Listen, xo: [f32; 2]) {
        let rate = self.rate;
        let bw = std::f32::consts::FRAC_1_SQRT_2;
        // (kind, Hz, Q, dB): 0 high pass, 1 low pass, 2 peak.
        let chain: &[(u8, f32, f32, f32)] = match mode {
            // Linkwitz-Riley (two Butterworths), so the bands add up.
            Listen::Low => &[(1, xo[0], bw, 0.0), (1, xo[0], bw, 0.0)],
            Listen::Mid => &[
                (0, xo[0], bw, 0.0),
                (0, xo[0], bw, 0.0),
                (1, xo[1], bw, 0.0),
                (1, xo[1], bw, 0.0),
            ],
            Listen::High => &[(0, xo[1], bw, 0.0), (0, xo[1], bw, 0.0)],
            // Cheap earbuds: little deep bass, a mid-bass bump, a hard
            // peak in the presence, the air gone.
            Listen::Earbuds => &[
                (0, 90.0, bw, 0.0),
                (2, 180.0, 0.9, 2.5),
                (2, 3000.0, 1.6, 4.0),
                (2, 7000.0, 2.0, -3.0),
                (1, 13_000.0, bw, 0.0),
            ],
            // Laptop speakers: nothing under 200 Hz, a boxy middle, a
            // narrow image.
            Listen::Laptop => &[
                (0, 200.0, 0.541, 0.0),
                (0, 200.0, 1.307, 0.0),
                (2, 900.0, 1.2, 4.0),
                (2, 3500.0, 1.5, 2.0),
                (1, 9000.0, bw, 0.0),
            ],
            // A car: the cabin lifts the lows, a muddy low middle, the
            // highs rolled off, the image half as wide.
            Listen::Car => &[
                (0, 35.0, bw, 0.0),
                (2, 60.0, 0.7, 6.0),
                (2, 250.0, 1.0, -3.0),
                (2, 3000.0, 1.0, 1.5),
                (1, 11_000.0, bw, 0.0),
            ],
            _ => &[],
        };
        for ch in self.f.iter_mut() {
            for (b, &(k, hz, q, db)) in ch.iter_mut().zip(chain) {
                *b = Biquad::new(k, hz, q, db, rate);
            }
        }
        self.n = chain.len();
        self.width = match mode {
            Listen::Laptop => 0.4,
            Listen::Car => 0.6,
            _ => 1.0,
        };
        self.xf = Crossfeed::new(rate);
    }

    #[inline]
    pub fn run(&mut self, mode: Listen, a: f32, z: f32) -> (f32, f32) {
        match mode {
            Listen::Off => (a, z),
            Listen::Side => {
                let s = 0.5 * (a - z);
                (s, s)
            }
            Listen::Left => (a, a),
            Listen::Right => (z, z),
            Listen::Swap => (z, a),
            Listen::Crossfeed => self.xf.run(a, z),
            _ => {
                let (mut a, mut z) = (a, z);
                if self.width < 1.0 {
                    let m = 0.5 * (a + z);
                    let s = 0.5 * (a - z) * self.width;
                    a = m + s;
                    z = m - s;
                }
                let n = self.n;
                for b in self.f[0][..n].iter_mut() {
                    a = b.run(a);
                }
                for b in self.f[1][..n].iter_mut() {
                    z = b.run(z);
                }
                (a, z)
            }
        }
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
    /// 1.20 listen: the mode heard (with its crossovers) and its fade
    /// (a change fades out, then in, like the speaker sets).
    lis: Listen,
    lis_xo: [f32; 2],
    lis_g: f32,
    lis_dsp: ListenDsp,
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
            lis: Listen::Off,
            lis_xo: crate::outs::XOVER,
            lis_g: 1.0,
            lis_dsp: ListenDsp::new(rate),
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
            && self.lis == Listen::Off
            && self.lis_g == 1.0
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
        // 1.20 listen: the crossovers only matter to a band solo.
        let lis_xo = if cmd.listen.band() {
            cmd.xover
        } else {
            self.lis_xo
        };
        let listen = cmd.listen != Listen::Off || self.lis != Listen::Off || self.lis_g < 1.0;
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
            let mut g = self.g * self.spk_g;
            if listen {
                // 1.20 listen: fade out, switch, fade in.
                if self.lis != cmd.listen || self.lis_xo != lis_xo {
                    self.lis_g -= step;
                    if self.lis_g <= 0.0 {
                        self.lis_g = 0.0;
                        self.lis = cmd.listen;
                        self.lis_xo = lis_xo;
                        self.lis_dsp.set(self.lis, lis_xo);
                    }
                } else if self.lis_g < 1.0 {
                    self.lis_g = (self.lis_g + step).min(1.0);
                }
                (a, z) = self.lis_dsp.run(self.lis, a, z);
                g *= self.lis_g;
            }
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

    /// The level (dB) of a sine at `f` through LISTEN `mode` (left out).
    fn listen_level(mode: Listen, f: f32, left_only: bool) -> (f32, f32) {
        let rate = 48_000.0;
        let mut st = Studio::new(rate);
        st.cmd.listen = mode;
        let n = 48_000;
        let x: Vec<f32> = (0..n)
            .map(|k| (std::f32::consts::TAU * f * k as f32 / rate).sin() * 0.5)
            .collect();
        let (mut a, mut b) = (x.clone(), if left_only { vec![0.0; n] } else { x });
        st.monitor(&mut a, &mut b, None, None);
        let pk = |v: &[f32]| v[24_000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let db = |p: f32| 20.0 * (p / 0.5).max(1e-9).log10();
        (db(pk(&a)), db(pk(&b)))
    }

    #[test]
    fn listen_side_left_right_and_swap() {
        let mut st = Studio::new(48_000.0);
        st.cmd.listen = Listen::Side;
        // A centred (mono) signal has no side.
        let (a, b, ..) = run(&mut st, 4800, 0.5, 0.5);
        assert!(a[4799].abs() < 1e-6 && b[4799].abs() < 1e-6);
        let (a, b, ..) = run(&mut st, 480, 0.5, -0.5);
        assert!((a[479] - 0.5).abs() < 1e-6 && (b[479] - 0.5).abs() < 1e-6);
        st.cmd.listen = Listen::Swap;
        let _ = run(&mut st, 4800, 0.8, 0.2);
        let (a, b, ..) = run(&mut st, 480, 0.8, 0.2);
        assert!((a[479] - 0.2).abs() < 1e-6 && (b[479] - 0.8).abs() < 1e-6);
        st.cmd.listen = Listen::Right;
        let _ = run(&mut st, 4800, 0.8, 0.2);
        let (a, b, ..) = run(&mut st, 480, 0.8, 0.2);
        assert!((a[479] - 0.2).abs() < 1e-6 && (b[479] - 0.2).abs() < 1e-6);
        // Off again: back at rest, the outputs exactly the mix.
        st.cmd.listen = Listen::Off;
        let _ = run(&mut st, 4800, 0.8, 0.2);
        assert!(st.at_rest());
        let (a, b, ..) = run(&mut st, 480, 0.8, 0.2);
        assert_eq!((a[479], b[479]), (0.8, 0.2));
    }

    #[test]
    fn listen_changes_fade_without_a_click() {
        let mut st = Studio::new(48_000.0);
        let _ = run(&mut st, 480, 0.5, 0.5);
        st.cmd.listen = Listen::Left;
        let (a, ..) = run(&mut st, 4800, 0.5, -0.5);
        let jump = a
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(jump < 0.01, "{jump}");
        // It dipped to silence on the way (out, switch, in).
        assert!(a.iter().any(|x| x.abs() < 0.01));
        assert!((a[4799] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn listen_band_solo_splits_at_the_crossovers() {
        let (lo60, _) = listen_level(Listen::Low, 60.0, false);
        let (hi60, _) = listen_level(Listen::High, 60.0, false);
        let (mid1k, _) = listen_level(Listen::Mid, 1000.0, false);
        let (lo1k, _) = listen_level(Listen::Low, 1000.0, false);
        let (hi8k, _) = listen_level(Listen::High, 8000.0, false);
        let (mid8k, _) = listen_level(Listen::Mid, 8000.0, false);
        assert!(lo60.abs() < 1.0, "{lo60}");
        assert!(hi60 < -40.0, "{hi60}");
        assert!(mid1k.abs() < 1.0, "{mid1k}");
        assert!(lo1k < -30.0, "{lo1k}");
        assert!(hi8k.abs() < 1.0, "{hi8k}");
        assert!(mid8k < -20.0, "{mid8k}");
        // At a crossover point both bands are 6 dB down (Linkwitz-Riley).
        let (lo150, _) = listen_level(Listen::Low, 150.0, false);
        assert!((lo150 + 6.0).abs() < 0.5, "{lo150}");
    }

    #[test]
    fn listen_approximations_shape_like_their_speakers() {
        let (lap60, _) = listen_level(Listen::Laptop, 60.0, false);
        let (lap1k, _) = listen_level(Listen::Laptop, 1000.0, false);
        assert!(lap60 < lap1k - 20.0, "{lap60} {lap1k}");
        let (car60, _) = listen_level(Listen::Car, 60.0, false);
        let (car1k, _) = listen_level(Listen::Car, 1000.0, false);
        assert!(car60 > car1k + 3.0, "{car60} {car1k}");
        let (ear30, _) = listen_level(Listen::Earbuds, 30.0, false);
        let (ear3k, _) = listen_level(Listen::Earbuds, 3000.0, false);
        assert!(ear3k > ear30 + 10.0, "{ear30} {ear3k}");
        // The laptop's image is narrow: a hard-left sound reaches the right.
        let (l, r) = listen_level(Listen::Laptop, 1000.0, true);
        // (40 % of the width: the other side about 7.4 dB down.)
        assert!(r > l - 9.0 && r < l - 5.0, "{l} {r}");
    }

    #[test]
    fn crossfeed_puts_the_lows_of_one_side_in_the_other_ear() {
        let (l, r) = listen_level(Listen::Crossfeed, 200.0, true);
        // bs2b at 4.5 dB: the other ear about 5 to 8 dB down in the lows.
        assert!(r < l - 3.0 && r > l - 12.0, "{l} {r}");
        let (l, r) = listen_level(Listen::Crossfeed, 8000.0, true);
        assert!(r < l - 15.0, "{l} {r}");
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

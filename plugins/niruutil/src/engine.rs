//! The signal path, all at zero latency:
//!
//! in -> trim -> (DC filter) -> polarity -> swap -> channels -> width and
//! bass mono -> balance -> gain -> (mono check) -> out, and the meters on
//! the output.
//!
//! Switches (polarity, swap, channels, DC, mono check) crossfade over
//! 10 ms between the old and the new routing; levels, width, bass mono and
//! balance glide. At the default settings the output is the input, bit for
//! bit.
use crate::meter::Meter;
use crate::params::*;
use niruaudio::dsp::{db_to_gain, Biquad, Ramp, Shape};
use niruaudio::shared::AtomicF32;

pub mod scope {
    /// The spectrum ring's write position.
    pub const POS: usize = 0;
    pub const MOMENTARY: usize = 1;
    pub const SHORT: usize = 2;
    pub const INTEGRATED: usize = 3;
    pub const TRUE_PEAK: usize = 4;
    pub const CORRELATION: usize = 5;
    /// The vectorscope ring's write position.
    pub const VEC_POS: usize = 6;
    /// Momentary loudness range shown on the bar: its maximum.
    pub const MAX_M: usize = 7;
    /// The sample rate (the spectrum's frequency scale).
    pub const RATE: usize = 8;
    /// Pairs (left, right), every second sample.
    pub const VEC: usize = 16;
    pub const VEC_PAIRS: usize = 384;
    /// The mono sum for the spectrum.
    pub const SPEC: usize = VEC + 2 * VEC_PAIRS;
    pub const SPEC_LEN: usize = 4096;
    pub const LEN: usize = SPEC + SPEC_LEN;
}

/// The switches that route the signal.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Route {
    inv_l: bool,
    inv_r: bool,
    swap: bool,
    dc: bool,
    mode: usize,
    mono: bool,
}

impl Route {
    fn of(v: &[f32]) -> Self {
        Route {
            inv_l: v[INVERT_L] >= 0.5,
            inv_r: v[INVERT_R] >= 0.5,
            swap: v[SWAP] >= 0.5,
            dc: v[DC] >= 0.5,
            mode: (v[MODE].max(0.0) as usize).min(MODES.len() - 1),
            mono: v[MONO_CHECK] >= 0.5,
        }
    }

    /// The channel stage for raw `(l, r)` and DC-filtered `(dl, dr)`.
    #[inline]
    fn route(&self, l: f32, r: f32, dl: f32, dr: f32) -> (f32, f32) {
        let (mut a, mut b) = if self.dc { (dl, dr) } else { (l, r) };
        if self.inv_l {
            a = -a;
        }
        if self.inv_r {
            b = -b;
        }
        if self.swap {
            std::mem::swap(&mut a, &mut b);
        }
        match self.mode {
            M_MONO => {
                let m = 0.5 * (a + b);
                (m, m)
            }
            M_LEFT => (a, a),
            M_RIGHT => (b, b),
            M_MID => {
                let m = 0.5 * (a + b);
                (m, m)
            }
            M_SIDE => {
                let s = 0.5 * (a - b);
                (s, s)
            }
            M_ENCODE => (0.5 * (a + b), 0.5 * (a - b)),
            M_DECODE => (a + b, a - b),
            _ => (a, b),
        }
    }
}

pub struct Engine {
    sr: f32,
    route: Route,
    old: Route,
    /// 0..1 from the old routing to the new.
    xf: f32,
    xf_step: f32,
    trim: Ramp,
    gain: Ramp,
    bal_l: Ramp,
    bal_r: Ramp,
    width: Ramp,
    /// How much of the side's lows are removed (0..1), and where.
    bass: Ramp,
    bass_hz: f32,
    bass_hp: [Biquad; 2],
    dc_r: f32,
    dc_x: [f32; 2],
    dc_y: [f32; 2],
    pub meter: Meter,
    playing: bool,
    spec_pos: usize,
    vec_pos: usize,
    vec_skip: bool,
    max_m: f32,
}

const RAMP_S: f32 = 0.02;

impl Engine {
    pub fn new(sr: f32) -> Self {
        let sr = sr.max(8000.0);
        let ramp = |v: f32| {
            let mut r = Ramp::new(v);
            r.set_len((RAMP_S * sr) as u32);
            r
        };
        let mut e = Engine {
            sr,
            route: Route::of(&defaults()),
            old: Route::of(&defaults()),
            xf: 1.0,
            xf_step: 1.0 / (0.01 * sr),
            trim: ramp(1.0),
            gain: ramp(1.0),
            bal_l: ramp(1.0),
            bal_r: ramp(1.0),
            width: ramp(1.0),
            bass: ramp(0.0),
            bass_hz: 0.0,
            bass_hp: [Biquad::default(); 2],
            dc_r: (-std::f32::consts::TAU * 5.0 / sr).exp(),
            dc_x: [0.0; 2],
            dc_y: [0.0; 2],
            meter: Meter::new(sr),
            playing: false,
            spec_pos: 0,
            vec_pos: 0,
            vec_skip: false,
            max_m: -120.0,
        };
        e.design_bass(120.0);
        e
    }

    pub fn reset(&mut self) {
        self.xf = 1.0;
        self.old = self.route;
        self.dc_x = [0.0; 2];
        self.dc_y = [0.0; 2];
        for b in self.bass_hp.iter_mut() {
            b.reset();
        }
        self.meter.reset();
        self.max_m = -120.0;
    }

    /// Bass mono: a 4th-order high-pass on the side (two Butterworth
    /// sections, a Linkwitz-Riley slope).
    fn design_bass(&mut self, hz: f32) {
        if hz == self.bass_hz {
            return;
        }
        self.bass_hz = hz;
        // One biquad per channel would only be 2nd order: the side is
        // mono, so the two "channels" here are the two cascaded sections.
        for b in self.bass_hp.iter_mut() {
            b.design(
                Shape::HighPass,
                self.sr,
                hz,
                std::f32::consts::FRAC_1_SQRT_2,
                0.0,
            );
        }
    }

    fn targets(&mut self, v: &[f32]) {
        let r = Route::of(v);
        if r != self.route {
            // A new switch: fade from what is heard now.
            self.old = if self.xf >= 1.0 { self.route } else { self.old };
            self.route = r;
            self.xf = 0.0;
        }
        self.trim.set(db_to_gain(v[TRIM]));
        self.gain.set(db_to_gain(v[GAIN]));
        let b = v[BALANCE] * 0.01;
        self.bal_l.set((1.0 - b).min(1.0));
        self.bal_r.set((1.0 + b).min(1.0));
        let stereo = stereo_out(self.route.mode);
        self.width
            .set(if stereo { v[WIDTH_PCT] * 0.01 } else { 1.0 });
        let bass_on = stereo && v[BASS_MONO] > PARAMS[BASS_MONO].min + 0.5;
        self.bass.set(if bass_on { 1.0 } else { 0.0 });
        if bass_on {
            self.design_bass(v[BASS_MONO]);
        }
    }

    pub fn process(
        &mut self,
        v: &[f32],
        playing: bool,
        l: &mut [f32],
        r: &mut [f32],
        scope: Option<&[AtomicF32]>,
    ) {
        if playing && !self.playing {
            // A new pass: a new integrated loudness and peak.
            self.meter.reset();
            self.max_m = -120.0;
        }
        self.playing = playing;
        self.targets(v);
        let n = l.len().min(r.len());
        let sc = scope.filter(|s| s.len() >= scope::LEN);
        let dc_r = self.dc_r;
        for i in 0..n {
            let t = self.trim.next();
            let (x0, x1) = (l[i] * t, r[i] * t);
            // The DC filter always runs, so switching it in is seamless.
            let mut d = [0.0f32; 2];
            for (k, x) in [x0, x1].into_iter().enumerate() {
                let y = x - self.dc_x[k] + dc_r * self.dc_y[k];
                self.dc_x[k] = x;
                self.dc_y[k] = if y.abs() < 1e-30 { 0.0 } else { y };
                d[k] = y;
            }
            let (mut a, mut b) = self.route.route(x0, x1, d[0], d[1]);
            if self.xf < 1.0 {
                self.xf = (self.xf + self.xf_step).min(1.0);
                let (oa, ob) = self.old.route(x0, x1, d[0], d[1]);
                a = oa + (a - oa) * self.xf;
                b = ob + (b - ob) * self.xf;
            }
            // Width and bass mono, only when they do something.
            let w = self.width.next();
            let bm = self.bass.next();
            if w != 1.0 || bm > 0.0 || self.bass.is_moving() || self.width.is_moving() {
                let m = 0.5 * (a + b);
                let mut s = 0.5 * (a - b) * w;
                let h0 = self.bass_hp[0].tick(s);
                let hp = self.bass_hp[1].tick(h0);
                s += bm * (hp - s);
                a = m + s;
                b = m - s;
            }
            let g = self.gain.next();
            a *= self.bal_l.next() * g;
            b *= self.bal_r.next() * g;
            if self.route.mono || (self.xf < 1.0 && self.old.mono) {
                // Mono check: the mono sum, faded with the routing.
                let m = 0.5 * (a + b);
                let k = match (self.old.mono, self.route.mono) {
                    (true, true) => 1.0,
                    (false, true) => self.xf,
                    (true, false) => 1.0 - self.xf,
                    _ => 0.0,
                };
                a += (m - a) * k;
                b += (m - b) * k;
            }
            l[i] = a;
            r[i] = b;
            self.meter.tick(a, b);
            if let Some(s) = sc {
                s[scope::SPEC + self.spec_pos].set(0.5 * (a + b));
                self.spec_pos = (self.spec_pos + 1) % scope::SPEC_LEN;
                self.vec_skip = !self.vec_skip;
                if self.vec_skip {
                    s[scope::VEC + 2 * self.vec_pos].set(a);
                    s[scope::VEC + 2 * self.vec_pos + 1].set(b);
                    self.vec_pos = (self.vec_pos + 1) % scope::VEC_PAIRS;
                }
            }
        }
        let m = &self.meter;
        self.max_m = self.max_m.max(m.momentary);
        if let Some(s) = sc {
            s[scope::POS].set(self.spec_pos as f32);
            s[scope::VEC_POS].set(self.vec_pos as f32);
            s[scope::MOMENTARY].set(m.momentary);
            s[scope::SHORT].set(m.short_term);
            s[scope::INTEGRATED].set(m.integrated);
            s[scope::TRUE_PEAK].set(m.true_peak);
            s[scope::CORRELATION].set(m.correlation);
            s[scope::MAX_M].set(self.max_m);
            s[scope::RATE].set(self.sr);
        }
    }
}

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

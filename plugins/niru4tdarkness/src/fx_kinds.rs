//! The effect kinds a slot makes itself (the others are the suite's
//! engines, see `fxslot`): wow and flutter, Lo-fi, Soft Drive and Spring.
//! Each one makes its wet signal in place from a sub-block of at most
//! `niruaudio::engines::dark::util::SUB` samples; nothing allocates after
//! `new`.
use niruaudio::dsp::oversample::Oversampler;
use niruaudio::dsp::{Biquad, Shape};
use niruaudio::engines::drone::dsp::Rng;

/// Flush a value that has decayed into the denormal range.
#[inline]
fn flush(x: f32) -> f32 {
    if x.abs() < 1e-20 {
        0.0
    } else {
        x
    }
}

// ------------------------------------------------------------ wow

/// Wow and flutter: a short delay moved by a slow wandering wow and a
/// faster flutter, the way a worn capstan pulls the tape. At depth 0 the
/// delay stays still (a fixed 3 ms).
pub struct Wow {
    sr: f32,
    buf: [Vec<f32>; 2],
    w: usize,
    mask: usize,
    ph: f32,
    ph_f: f32,
    wander: f32,
    target: f32,
    count: u32,
    rng: Rng,
    depth: f32,
}

impl Wow {
    pub fn new(sr: f32, seed: u32) -> Self {
        let n = ((sr * 0.03) as usize).next_power_of_two();
        Wow {
            sr,
            buf: [vec![0.0; n], vec![0.0; n]],
            w: 0,
            mask: n - 1,
            ph: 0.0,
            ph_f: 0.0,
            wander: 0.0,
            target: 0.0,
            count: 0,
            rng: Rng::new(seed | 1),
            depth: 0.0,
        }
    }

    pub fn reset(&mut self) {
        for b in self.buf.iter_mut() {
            b.fill(0.0);
        }
        self.w = 0;
        self.depth = 0.0;
    }

    /// `depth` 0..1 (about 14 cents of wow at 1), `flutter` 0..1 of it.
    pub fn process(&mut self, depth: f32, flutter: f32, l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let base = 0.003 * sr;
        // Peak delay swing in samples for ~14 cents at 0.55 Hz.
        let swing = 0.0035 * sr;
        let a = 1.0 - (-1.0 / (0.02 * sr)).exp();
        let wa = 1.0 - (-1.0 / (0.4 * sr)).exp();
        for i in 0..l.len() {
            self.depth += (depth - self.depth) * a;
            if self.count == 0 {
                self.target = self.rng.bi();
                self.count = (sr * 0.7) as u32;
            }
            self.count -= 1;
            self.wander += (self.target - self.wander) * wa;
            self.ph = (self.ph + 0.55 / sr).fract();
            self.ph_f = (self.ph_f + 6.1 / sr).fract();
            let m = (self.ph * std::f32::consts::TAU).sin() * 0.6
                + self.wander * 0.4
                + (self.ph_f * std::f32::consts::TAU).sin() * 0.08 * flutter;
            let d = base + swing * self.depth * m;
            self.buf[0][self.w] = l[i];
            self.buf[1][self.w] = r[i];
            let pos = self.w as f32 - d;
            let pos = if pos < 0.0 {
                pos + (self.mask + 1) as f32
            } else {
                pos
            };
            let i0 = pos as usize;
            let fr = pos - i0 as f32;
            let i1 = (i0 + 1) & self.mask;
            let i0 = i0 & self.mask;
            l[i] = self.buf[0][i0] + (self.buf[0][i1] - self.buf[0][i0]) * fr;
            r[i] = self.buf[1][i0] + (self.buf[1][i1] - self.buf[1][i0]) * fr;
            self.w = (self.w + 1) & self.mask;
        }
    }
}

// ------------------------------------------------------------ lo-fi

/// An old sampler or a cassette dub: band-limited, then held at a lower
/// rate (with an anti-aliasing filter before and after), quantised in a
/// companded scale so the grain follows the sound (silence stays silent,
/// quiet notes are not buried in hiss), and a little wow.
pub struct Lofi {
    sr: f32,
    pre: [[Biquad; 2]; 2],
    post: [[Biquad; 2]; 2],
    hp: [Biquad; 2],
    hold: [f32; 2],
    phase: f32,
    key: (f32, f32),
    wow: Wow,
}

impl Lofi {
    pub fn new(sr: f32, seed: u32) -> Self {
        let mut hp = [Biquad::default(); 2];
        for h in hp.iter_mut() {
            h.design(Shape::HighPass, sr, 110.0, 0.6, 0.0);
        }
        Lofi {
            sr,
            pre: [[Biquad::default(); 2]; 2],
            post: [[Biquad::default(); 2]; 2],
            hp,
            hold: [0.0; 2],
            phase: 0.0,
            key: (f32::NAN, f32::NAN),
            wow: Wow::new(sr, seed ^ 0x10f1),
        }
    }

    pub fn reset(&mut self) {
        for c in 0..2 {
            for b in self.pre[c].iter_mut().chain(self.post[c].iter_mut()) {
                b.reset();
            }
            self.hp[c].reset();
        }
        self.hold = [0.0; 2];
        self.phase = 0.0;
        self.wow.reset();
    }

    /// `amount` 0..1: 24 kHz and 14 bits down to about 6 kHz and 7 bits;
    /// `texture` takes a little more of the bits, `motion` the wow.
    pub fn process(
        &mut self,
        amount: f32,
        motion: f32,
        texture: f32,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let rate = (24000.0 * (0.25f32).powf(amount)).min(self.sr * 0.5);
        let bits = 14.0 - 7.0 * amount - 2.0 * texture * amount;
        let cut = (rate * 0.42).min(self.sr * 0.45);
        let k = ((cut / 50.0).round(), 0.0);
        if k != self.key {
            self.key = k;
            for c in 0..2 {
                self.pre[c][0].design(Shape::LowPass, self.sr, cut, 0.54, 0.0);
                self.pre[c][1].design(Shape::LowPass, self.sr, cut, 1.31, 0.0);
                self.post[c][0].design(Shape::LowPass, self.sr, cut, 0.54, 0.0);
                self.post[c][1].design(Shape::LowPass, self.sr, cut * 0.9, 1.31, 0.0);
            }
        }
        let steps = 2f32.powf(bits - 1.0);
        const MU: f32 = 64.0;
        let norm = 1.0 / (1.0 + MU).ln();
        let q = |x: f32| -> f32 {
            let x = x.clamp(-1.5, 1.5);
            let c = x.signum() * (1.0 + MU * x.abs()).ln() * norm;
            let c = (c * steps).round() / steps;
            c.signum() * ((c.abs() / norm).exp() - 1.0) / MU
        };
        let step = rate / self.sr;
        for i in 0..l.len() {
            let a = self.hp[0].tick(l[i]);
            let a = self.pre[0][0].tick(a);
            let a = self.pre[0][1].tick(a);
            let b = self.hp[1].tick(r[i]);
            let b = self.pre[1][0].tick(b);
            let b = self.pre[1][1].tick(b);
            self.phase += step;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.hold = [q(a), q(b)];
            }
            let a = self.post[0][0].tick(self.hold[0]);
            l[i] = flush(self.post[0][1].tick(a));
            let b = self.post[1][0].tick(self.hold[1]);
            r[i] = flush(self.post[1][1].tick(b));
        }
        self.wow.process(0.15 + 0.6 * motion * amount, 0.5, l, r);
    }
}

// ------------------------------------------------------------ drive

/// Soft Drive at twice the rate: a round, slightly asymmetric curve (a
/// little second harmonic), darker as it is driven, the level kept about
/// where it was.
pub struct Drive {
    sr: f32,
    os: [Oversampler; 2],
    tone: [Biquad; 2],
    dc: [f32; 2],
    dc_a: f32,
    key: f32,
}

const BIAS: f32 = 0.18;

#[inline]
fn curve(x: f32) -> f32 {
    // tanh-like rational curve, slope 1 at the bias point removed.
    let f = |v: f32| {
        let v = v.clamp(-3.0, 3.0);
        v * (27.0 + v * v) / (27.0 + 9.0 * v * v)
    };
    f(x + BIAS) - f(BIAS)
}

impl Drive {
    pub fn new(sr: f32) -> Self {
        let mut os = [Oversampler::new(), Oversampler::new()];
        for o in os.iter_mut() {
            o.set_factor(2);
        }
        Drive {
            sr,
            os,
            tone: [Biquad::default(); 2],
            dc: [0.0; 2],
            dc_a: 1.0 - (-std::f32::consts::TAU * 10.0 / sr).exp(),
            key: f32::NAN,
        }
    }

    pub fn reset(&mut self) {
        for o in self.os.iter_mut() {
            o.reset();
        }
        for t in self.tone.iter_mut() {
            t.reset();
        }
        self.dc = [0.0; 2];
    }

    pub fn process(&mut self, amount: f32, texture: f32, l: &mut [f32], r: &mut [f32]) {
        let gain = 1.0 + 11.0 * amount.powf(1.5);
        // The curve's slope at the bias point is below 1; compensate it
        // and part of the compression, so the level stays close.
        let post = 1.0 / gain.powf(0.72);
        let cut = (14000.0 * (0.22f32).powf(amount) * (1.0 - 0.35 * texture)).max(1800.0);
        if (cut - self.key).abs() > 1.0 {
            self.key = cut;
            for t in self.tone.iter_mut() {
                t.design(Shape::LowPass, self.sr, cut.min(self.sr * 0.45), 0.6, 0.0);
            }
        }
        for (c, buf) in [l, r].into_iter().enumerate() {
            for x in buf.iter_mut() {
                let y = self.os[c].process(*x * gain, curve) * post;
                let y = self.tone[c].tick(y);
                self.dc[c] += self.dc_a * (y - self.dc[c]);
                *x = flush(y - self.dc[c]);
                self.dc[c] = flush(self.dc[c]);
            }
        }
    }
}

// ------------------------------------------------------------ spring

const SPRINGS: usize = 3;
const STAGES: usize = 10;

/// One spring: a chain of first-order allpasses (the dispersion that makes
/// the chirp and the drip), then a delay with damped feedback (the
/// round-trip of the wave along the coil).
struct Coil {
    ap_x: [f32; STAGES],
    ap_y: [f32; STAGES],
    ap_a: f32,
    buf: Vec<f32>,
    w: usize,
    len: usize,
    lp: f32,
    fb: f32,
}

impl Coil {
    fn new(len: usize, ap_a: f32) -> Self {
        Coil {
            ap_x: [0.0; STAGES],
            ap_y: [0.0; STAGES],
            ap_a,
            buf: vec![0.0; len + 4],
            w: 0,
            len,
            lp: 0.0,
            fb: 0.0,
        }
    }
    fn reset(&mut self) {
        self.ap_x = [0.0; STAGES];
        self.ap_y = [0.0; STAGES];
        self.buf.fill(0.0);
        self.w = 0;
        self.lp = 0.0;
    }
    #[inline]
    fn tick(&mut self, x: f32, g: f32, damp: f32) -> f32 {
        // The returning wave and the new input go through the coil.
        let back = self.buf[self.w];
        let mut s = x + flush(self.lp) * g;
        for k in 0..STAGES {
            let y = -self.ap_a * s + self.ap_x[k] + self.ap_a * self.ap_y[k];
            self.ap_x[k] = s;
            self.ap_y[k] = flush(y);
            s = y;
        }
        self.buf[self.w] = s;
        self.w += 1;
        if self.w >= self.len {
            self.w = 0;
        }
        self.lp += (back - self.lp) * damp;
        self.fb = back;
        back
    }
}

/// Spring reverb: three coils of different lengths for each side, fed
/// band-limited (no boom, no hiss), dark in the loop.
pub struct Spring {
    sr: f32,
    coils: [[Coil; SPRINGS]; 2],
    inp: [[Biquad; 2]; 2],
    t60: f32,
    ph: f32,
}

impl Spring {
    pub fn new(sr: f32) -> Self {
        let ms = [[37.0, 43.3, 51.1], [39.7, 46.1, 54.9]];
        let coils = std::array::from_fn(|c| {
            std::array::from_fn(|k| {
                let len = (ms[c][k] * 0.001 * sr) as usize;
                Coil::new(len.max(8), 0.62 - 0.05 * k as f32)
            })
        });
        let mut inp = [[Biquad::default(); 2]; 2];
        for c in inp.iter_mut() {
            c[0].design(Shape::HighPass, sr, 180.0, 0.6, 0.0);
            c[1].design(Shape::LowPass, sr, 4200.0f32.min(sr * 0.45), 0.6, 0.0);
        }
        Spring {
            sr,
            coils,
            inp,
            t60: 2.0,
            ph: 0.0,
        }
    }

    pub fn reset(&mut self) {
        for side in self.coils.iter_mut() {
            for c in side.iter_mut() {
                c.reset();
            }
        }
        for c in self.inp.iter_mut() {
            c[0].reset();
            c[1].reset();
        }
    }

    pub fn tail_s(&self) -> f32 {
        self.t60 + 0.1
    }

    /// `amount` sets the decay (1.2 to 4.5 s) as well as the wet level in
    /// the slot; `texture` darkens the loop, `motion` sways the coils.
    pub fn process(
        &mut self,
        amount: f32,
        motion: f32,
        texture: f32,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        self.t60 = 1.2 + 3.3 * amount;
        let damp_hz = 3600.0 * (1.0 - 0.55 * texture);
        let damp = 1.0 - (-std::f32::consts::TAU * damp_hz / self.sr).exp();
        let n = l.len();
        self.ph = (self.ph + n as f32 * 0.3 / self.sr).fract();
        let sway = 1.0 + 0.04 * motion * (self.ph * std::f32::consts::TAU).sin();
        let mut gs = [[0.0f32; SPRINGS]; 2];
        for (c, side) in self.coils.iter().enumerate() {
            for (k, coil) in side.iter().enumerate() {
                let d = coil.len as f32 / self.sr;
                gs[c][k] = (10f32.powf(-3.0 * d / self.t60) * sway).min(0.97);
            }
        }
        for i in 0..n {
            let a = self.inp[0][0].tick(l[i]);
            let a = self.inp[0][1].tick(a);
            let b = self.inp[1][0].tick(r[i]);
            let b = self.inp[1][1].tick(b);
            let mut ol = 0.0;
            let mut or = 0.0;
            for k in 0..SPRINGS {
                ol += self.coils[0][k].tick(a, gs[0][k], damp);
                or += self.coils[1][k].tick(b, gs[1][k], damp);
            }
            l[i] = ol * 0.55;
            r[i] = or * 0.55;
        }
    }
}

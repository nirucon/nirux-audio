//! The static EQ: six bands of NIRUEQ's sections (`niruaudio::dsp::sos`)
//! in f64, AMOUNT over every band, level match and the A/B bypass.
//!
//! Each band glides: frequency, gain and Q follow their knobs over about
//! 20 ms (the sections are designed again while they move, every 32
//! samples), a band switched on, off or to another type fades its gain
//! (or, for the cuts, a blend with its input) out and in, and A/B fades
//! between the EQ and the input. Nothing allocates; a band that is off
//! costs nothing.
use crate::analysis::{band_freq, NB};
use crate::params::*;
use niruaudio::dsp::sos::{butterworth_qs, Coefs};

/// Samples per control step.
pub const SLICE: usize = 32;
/// About 100 ms at 48 kHz (`Band::hold`).
const HOLD_SLICES: u32 = 150;
const GLIDE_MS: f32 = 20.0;
/// The level match looks at every `MATCH_STEP`th analysis band.
const MATCH_STEP: usize = 4;
const MATCH_N: usize = NB.div_ceil(MATCH_STEP);

/// A band's settings as the filter sees them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandSet {
    pub kind: usize,
    pub freq: f32,
    pub gain: f32,
    pub q: f32,
}

impl BandSet {
    pub const OFF: BandSet = BandSet {
        kind: T_OFF,
        freq: 1000.0,
        gain: 0.0,
        q: 0.9,
    };
}

/// The band `b` of `values` after AMOUNT (`amount` 0..1): gains scale,
/// a low cut slides down towards 10 Hz and a high cut up towards 22 kHz.
/// None when the band is off.
pub fn effective(values: &[f32], b: usize, amount: f32) -> Option<BandSet> {
    let kind = values[band(b, B_TYPE)].round().max(0.0) as usize;
    if kind == T_OFF || kind >= BAND_TYPES.len() || values[band(b, B_ON)] < 0.5 {
        return None;
    }
    let f = values[band(b, B_FREQ)].clamp(20.0, 20000.0);
    let a = amount.clamp(0.0, 1.0);
    let freq = match kind {
        T_HP12 | T_HP24 => 10.0 * (f / 10.0).powf(a),
        T_LP12 | T_LP24 => 22000.0 * (f / 22000.0).powf(a),
        _ => f,
    };
    Some(BandSet {
        kind,
        freq,
        gain: values[band(b, B_GAIN)] * a,
        q: values[band(b, B_Q)].clamp(0.3, 12.0),
    })
}

/// The sections of a band (up to two).
pub fn sections(s: &BandSet, sr: f32) -> ([Coefs; 2], usize) {
    let id = Coefs::IDENTITY;
    let f = s.freq.min(sr * 0.49);
    // A flat bell or shelf keeps its poles (the kit returns the identity
    // at exactly 0 dB, whose coefficients are far from a nearly flat one):
    // a band fading out then glides smoothly into silence of its effect.
    let gain = if s.gain.abs() < 1e-3 { 1e-3 } else { s.gain };
    match s.kind {
        T_HP12 => ([Coefs::high_pass(sr, f, s.q as f64), id], 1),
        T_LP12 => ([Coefs::low_pass(sr, f, s.q as f64), id], 1),
        T_HP24 | T_LP24 => {
            let q = butterworth_qs(4);
            let mk = |q: f64| {
                if s.kind == T_HP24 {
                    Coefs::high_pass(sr, f, q)
                } else {
                    Coefs::low_pass(sr, f, q)
                }
            };
            ([mk(q[0]), mk(q[1])], 2)
        }
        T_LOW_SHELF => ([Coefs::low_shelf(sr, f, s.q.min(2.0), gain), id], 1),
        T_HIGH_SHELF => ([Coefs::high_shelf(sr, f, s.q.min(2.0), gain), id], 1),
        T_BELL => ([Coefs::peak(sr, f, s.q, gain), id], 1),
        _ => ([id, id], 0),
    }
}

/// The sections of a set of bands, designed once.
pub struct Designed {
    c: [[Coefs; 2]; BANDS],
    n: [usize; BANDS],
}

impl Designed {
    pub fn new(bands: &[Option<BandSet>], sr: f32) -> Designed {
        let mut d = Designed {
            c: [[Coefs::IDENTITY; 2]; BANDS],
            n: [0; BANDS],
        };
        for (i, s) in bands.iter().take(BANDS).enumerate() {
            if let Some(s) = s {
                let (c, n) = sections(s, sr);
                d.c[i] = c;
                d.n[i] = n;
            }
        }
        d
    }

    /// |H|^2 at `f`.
    pub fn mag2(&self, sr: f32, f: f32) -> f64 {
        let w = std::f64::consts::TAU * f as f64 / sr as f64;
        let (c1, c2) = (w.cos(), (2.0 * w).cos());
        let mut m = 1.0;
        for (c, n) in self.c.iter().zip(&self.n) {
            for cc in &c[..*n] {
                m *= cc.mag2_cos(c1, c2);
            }
        }
        m
    }
}

/// |H|^2 of a set of bands at `f`.
pub fn response_mag2(bands: &[Option<BandSet>], sr: f32, f: f32) -> f64 {
    Designed::new(bands, sr).mag2(sr, f)
}

/// The response in dB at `f`.
pub fn response_db(bands: &[Option<BandSet>], sr: f32, f: f32) -> f32 {
    (10.0 * response_mag2(bands, sr, f).max(1e-12).log10()) as f32
}

/// A rough loudness weighting per band (K-weighting's shape: a high
/// shelf of +4 dB above 2 kHz, a low cut at 60 Hz), as power.
fn k_weight(f: f32) -> f64 {
    let shelf = 1.0 + (10f64.powf(0.4) - 1.0) / (1.0 + (2000.0 / f as f64).powi(2));
    let hp = (f as f64 / 60.0).powi(4);
    shelf * hp / (1.0 + hp)
}

/// The gain that keeps the loudness of `spectrum` (band dB, or pink when
/// None) through `bands`: 1 / sqrt(weighted power ratio), limited to
/// +-12 dB.
pub fn match_gain(bands: &[Option<BandSet>], sr: f32, spectrum: Option<&[f32; NB]>) -> f32 {
    let d = Designed::new(bands, sr);
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for i in 0..MATCH_N {
        let k = (i * MATCH_STEP).min(NB - 1);
        let f = band_freq(k);
        if f >= sr * 0.48 {
            break;
        }
        let p = match spectrum {
            Some(s) if s[k] > crate::analysis::FLOOR => 10f64.powf(s[k] as f64 / 10.0),
            Some(_) => 0.0,
            None => 1.0,
        };
        let w = p * k_weight(f);
        a += w;
        b += w * d.mag2(sr, f);
    }
    if a <= 0.0 || b <= 0.0 {
        return 1.0;
    }
    ((a / b).sqrt() as f32).clamp(0.25, 4.0)
}

#[derive(Clone, Copy)]
struct Band {
    /// The type running now.
    kind: usize,
    /// The gliding settings (log2 frequency, gain dB, log2 Q).
    lf: f32,
    gain: f32,
    lq: f32,
    /// 0..1: how much of the band is in (fades on, off and type changes).
    mix: f32,
    /// The sections as designed for the end of this slice, and as they
    /// run now (they move there sample by sample: no steps).
    coefs: [Coefs; 2],
    cur: [[f64; 5]; 2],
    inc: [[f64; 5]; 2],
    ramping: bool,
    mix_cur: f32,
    mix_inc: f32,
    n: usize,
    /// Slices a faded bell or shelf keeps running flat before it stops,
    /// so what still rings in its state dies away instead of being cut.
    hold: u32,
    designed: (f32, f32, f32, f32),
    /// Direct form I state per channel and section: x1 x2 y1 y2.
    z: [[[f64; 4]; 2]; 2],
    live: bool,
}

impl Band {
    fn new() -> Self {
        Band {
            kind: T_OFF,
            lf: 10f32.log2(),
            gain: 0.0,
            lq: 0.0,
            mix: 0.0,
            coefs: [Coefs::IDENTITY; 2],
            cur: [arr(&Coefs::IDENTITY); 2],
            inc: [[0.0; 5]; 2],
            ramping: false,
            mix_cur: 0.0,
            mix_inc: 0.0,
            n: 0,
            hold: 0,
            designed: (f32::NAN, 0.0, 0.0, 0.0),
            z: [[[0.0; 4]; 2]; 2],
            live: false,
        }
    }

    /// One sample of both channels.
    #[inline]
    fn run(&mut self, xl: f32, xr: f32) -> (f32, f32) {
        if self.ramping {
            for s in 0..self.n {
                for k in 0..5 {
                    self.cur[s][k] += self.inc[s][k];
                }
            }
        }
        self.mix_cur += self.mix_inc;
        let mut out = [xl, xr];
        for (ch, o) in out.iter_mut().enumerate() {
            let mut v = *o as f64;
            for s in 0..self.n {
                let c = &self.cur[s];
                let z = &mut self.z[ch][s];
                let y = c[0] * v + c[1] * z[0] + c[2] * z[1] - c[3] * z[2] - c[4] * z[3];
                z[1] = z[0];
                z[0] = v;
                z[3] = z[2];
                z[2] = y;
                v = y;
            }
            let y = v as f32;
            if !has_gain(self.kind) {
                *o += self.mix_cur * (y - *o);
            } else {
                *o = y;
            }
        }
        (out[0], out[1])
    }

    /// The end of a slice: land exactly on the design.
    fn settle(&mut self) {
        if self.ramping {
            self.cur = [arr(&self.coefs[0]), arr(&self.coefs[1])];
            self.ramping = false;
        }
        self.mix_cur = self.mix;
        self.mix_inc = 0.0;
    }
}

fn arr(c: &Coefs) -> [f64; 5] {
    [c.b0, c.b1, c.b2, c.a1, c.a2]
}

/// A value that moves to its slice's target sample by sample.
#[derive(Clone, Copy)]
struct Lerp {
    cur: f32,
    inc: f32,
    to: f32,
}

impl Lerp {
    fn new(v: f32) -> Lerp {
        Lerp {
            cur: v,
            inc: 0.0,
            to: v,
        }
    }
    fn aim(&mut self, to: f32, m: usize) {
        self.to = to;
        self.inc = (to - self.cur) / m.max(1) as f32;
    }
    #[inline]
    fn next(&mut self) -> f32 {
        self.cur += self.inc;
        self.cur
    }
    fn settle(&mut self) {
        self.cur = self.to;
        self.inc = 0.0;
    }
}

pub struct Eq {
    sr: f32,
    bands: [Band; BANDS],
    /// Gliding: level match gain, output gain, A/B (1 = bypass).
    g_match: f32,
    g_out: f32,
    ab: f32,
    /// The same, sample by sample.
    l_match: Lerp,
    l_out: Lerp,
    l_ab: Lerp,
    glide: f32,
    fade: f32,
    /// Slices until the level match may be computed again.
    match_wait: u32,
    match_dirty: bool,
    target_match: f32,
    primed: bool,
}

impl Eq {
    pub fn new(sr: f32) -> Self {
        let sr = sr.max(8000.0);
        let steps = GLIDE_MS * 0.001 * sr / SLICE as f32;
        Eq {
            sr,
            bands: [Band::new(); BANDS],
            g_match: 1.0,
            g_out: 1.0,
            ab: 0.0,
            l_match: Lerp::new(1.0),
            l_out: Lerp::new(1.0),
            l_ab: Lerp::new(0.0),
            glide: 1.0 - (-1.0 / steps.max(1.0)).exp(),
            fade: (1.0 / steps.max(1.0)).min(1.0),
            match_wait: 0,
            match_dirty: true,
            target_match: 1.0,
            primed: false,
        }
    }

    pub fn reset(&mut self) {
        for b in &mut self.bands {
            b.z = [[[0.0; 4]; 2]; 2];
        }
        self.primed = false;
    }

    /// The level match must look again (a new learned spectrum).
    pub fn touch(&mut self) {
        self.match_dirty = true;
    }

    /// The level match gain now (linear).
    pub fn match_now(&self) -> f32 {
        self.g_match
    }

    /// Whether every band and gain has arrived (tests).
    pub fn settled(&self) -> bool {
        self.bands
            .iter()
            .all(|b| !b.live || b.mix >= 1.0 || b.mix <= 0.0)
    }

    /// One control step: glide towards `values`.
    fn control(&mut self, values: &[f32], spectrum: Option<&[f32; NB]>, m: usize) {
        let amount = (values[AMOUNT] * 0.01).clamp(0.0, 1.0);
        let jump = !self.primed;
        self.primed = true;
        let (glide, fade, sr) = (if jump { 1.0 } else { self.glide }, self.fade, self.sr);
        let mut moving = false;
        for (i, b) in self.bands.iter_mut().enumerate() {
            let want = effective(values, i, amount);
            let target_kind = want.map(|w| w.kind).unwrap_or(T_OFF);
            // Fade out before a change of type (or off), in after.
            let mix_to = if target_kind == b.kind && b.kind != T_OFF {
                1.0
            } else {
                0.0
            };
            if jump {
                b.mix = mix_to;
            } else if b.mix < mix_to {
                b.mix = (b.mix + fade).min(1.0);
            } else if b.mix > mix_to {
                b.mix = (b.mix - fade).max(0.0);
            }
            if b.mix > 0.0 || !has_gain(b.kind) {
                b.hold = HOLD_SLICES;
            } else if b.hold > 0 && target_kind != b.kind && !jump {
                b.hold -= 1;
            }
            let mut fresh = false;
            if b.mix <= 0.0 && target_kind != b.kind && (b.hold == 0 || jump) {
                b.kind = target_kind;
                b.z = [[[0.0; 4]; 2]; 2];
                fresh = true;
                if let Some(w) = want {
                    b.lf = w.freq.log2();
                    b.gain = w.gain;
                    b.lq = w.q.log2();
                }
                if jump {
                    b.mix = if b.kind == T_OFF { 0.0 } else { 1.0 };
                }
            }
            b.mix_inc = (b.mix - b.mix_cur) / m.max(1) as f32;
            b.live = b.kind != T_OFF && (b.mix > 0.0 || b.mix_cur > 0.0 || b.hold > 0);
            if !b.live {
                b.n = 0;
                b.mix_cur = 0.0;
                b.mix_inc = 0.0;
                continue;
            }
            if let Some(w) = want.filter(|w| w.kind == b.kind) {
                let (tf, tq) = (w.freq.log2(), w.q.log2());
                b.lf += (tf - b.lf) * glide;
                b.gain += (w.gain - b.gain) * glide;
                b.lq += (tq - b.lq) * glide;
                if (tf - b.lf).abs() < 1e-4 {
                    b.lf = tf;
                }
                if (w.gain - b.gain).abs() < 1e-3 {
                    b.gain = w.gain;
                }
                if (tq - b.lq).abs() < 1e-4 {
                    b.lq = tq;
                }
            }
            let g = if has_gain(b.kind) {
                b.gain * b.mix
            } else {
                b.gain
            };
            let key = (b.lf, g, b.lq, b.mix);
            if key != b.designed {
                moving = true;
                b.designed = key;
                let s = BandSet {
                    kind: b.kind,
                    freq: b.lf.exp2(),
                    gain: g,
                    q: b.lq.exp2(),
                };
                let (c, n) = sections(&s, sr);
                b.coefs = c;
                if fresh || jump || n != b.n {
                    b.cur = [arr(&c[0]), arr(&c[1])];
                    b.ramping = false;
                } else {
                    for k in 0..n {
                        let t = arr(&c[k]);
                        for i in 0..5 {
                            b.inc[k][i] = (t[i] - b.cur[k][i]) / m.max(1) as f64;
                        }
                    }
                    b.ramping = true;
                }
                b.n = n;
            }
        }
        // Level match: again after a change, at most every 8 steps (and
        // once more after the last move).
        if moving || jump {
            self.match_dirty = true;
        }
        if values[MATCH] < 0.5 {
            self.target_match = 1.0;
            self.match_dirty = true;
        } else if self.match_dirty && (self.match_wait == 0 || jump) {
            self.match_wait = 8;
            self.match_dirty = moving;
            let now = self.current();
            self.target_match = match_gain(&now, sr, spectrum);
        }
        self.match_wait = self.match_wait.saturating_sub(1);
        let out = niruaudio::dsp::db_to_gain(values[OUTPUT]);
        let ab = if values[BYPASS] >= 0.5 { 1.0 } else { 0.0 };
        if jump {
            self.g_match = self.target_match;
            self.g_out = out;
            self.ab = ab;
        } else {
            self.g_match += (self.target_match - self.g_match) * glide;
            self.g_out += (out - self.g_out) * glide;
            self.ab = if self.ab < ab {
                (self.ab + fade).min(1.0)
            } else {
                (self.ab - fade).max(ab)
            };
        }
        if jump {
            self.l_match = Lerp::new(self.g_match);
            self.l_out = Lerp::new(self.g_out);
            self.l_ab = Lerp::new(self.ab);
        }
        self.l_match.aim(self.g_match, m);
        self.l_out.aim(self.g_out, m);
        self.l_ab.aim(self.ab, m);
    }

    /// The bands as they sound now.
    fn current(&self) -> [Option<BandSet>; BANDS] {
        let mut out = [None; BANDS];
        for (o, b) in out.iter_mut().zip(&self.bands) {
            if b.live {
                *o = Some(BandSet {
                    kind: b.kind,
                    freq: b.lf.exp2(),
                    gain: if has_gain(b.kind) {
                        b.gain * b.mix
                    } else {
                        b.gain
                    },
                    q: b.lq.exp2(),
                });
            }
        }
        out
    }

    /// Process a stereo block in place. `spectrum` is the learned one (for
    /// the level match).
    pub fn process(
        &mut self,
        values: &[f32],
        spectrum: Option<&[f32; NB]>,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        let mut i = 0;
        while i < n {
            let m = SLICE.min(n - i);
            self.control(values, spectrum, m);
            let any = self.bands.iter().any(|b| b.live);
            for j in i..i + m {
                let (xl, xr) = (l[j], r[j]);
                let (mut yl, mut yr) = (xl, xr);
                if any {
                    for b in self.bands.iter_mut() {
                        if b.live {
                            (yl, yr) = b.run(yl, yr);
                        }
                    }
                }
                let (gm, go, ab) = (self.l_match.next(), self.l_out.next(), self.l_ab.next());
                let (wl, wr) = (yl * gm, yr * gm);
                l[j] = (wl + ab * (xl - wl)) * go;
                r[j] = (wr + ab * (xr - wr)) * go;
            }
            for b in self.bands.iter_mut() {
                b.settle();
            }
            self.l_match.settle();
            self.l_out.settle();
            self.l_ab.settle();
            i += m;
        }
    }
}

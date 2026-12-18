//! The tape machine.
//!
//! ```text
//! in -> input trim -> record level (drive) -> pre-emphasis
//!    -> [oversampled] magnetic hysteresis + saturation (bias, tape)
//!    -> de-emphasis -> head bump, low cut, high-frequency loss (speed, age)
//!    -> bias tone -> glue compressor -> wow & flutter -> hiss
//!    -> auto gain -> dry/wet mix -> output
//! ```
//!
//! Everything is computed per sample with no allocation. Age, Bias and
//! Speed glide (about 30 ms) and the filters are redesigned per 32-sample
//! slice only while they move; they are direct form I sections
//! (`filter.rs`), which stay smooth while their coefficients move. A
//! change of Tape crossfades the two curves (20 ms), Drive and Auto gain
//! ramp in dB, and Wow and Hiss fade in and out (the tape delay is always
//! written, so Wow never replays an old buffer). Neither a knob nor a
//! preset change clicks: going from every factory preset to the next with
//! a tone playing measured up to 57 times the tone's own second difference
//! in 0.5 (Mastering Kiss to Parallel Grit), 1.0 now.
use super::filter::{tick_pair, Biquad};
use super::params::*;
use crate::dsp::oversample::Oversampler2;
use crate::dsp::{db_to_gain, gain_to_db, time_coef, Noise, Ramp, Shape};

const SLICE: usize = 32;
/// Wow delay buffer, a power of two (holds over 20 ms at 192 kHz).
const DELAY: usize = 4096;

/// A soft clipper with slope 1 at zero, limited to +-1.
#[inline]
fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// The tape's transfer curves, all with slope 1 at zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Formula {
    /// How far below full scale the tape starts to bend (linear factor).
    headroom: f32,
    /// A small offset that makes the curve asymmetric: even harmonics.
    asym: f32,
    /// 0 = a long, round knee; 1 = a firmer knee near full level.
    knee: f32,
    /// Hysteresis width at neutral bias.
    width: f32,
}

pub fn formula(tape: usize) -> Formula {
    match tape {
        // Warm: an old ferric tape, early and round, rich in 2nd harmonic.
        0 => Formula {
            headroom: 1.0,
            asym: 0.11,
            knee: 0.0,
            width: 0.003,
        },
        // Hot: a high output tape, more level before it bends, then firmer.
        1 => Formula {
            headroom: 1.4,
            asym: 0.04,
            knee: 0.6,
            width: 0.002,
        },
        // Clean: modern and transparent, mostly glue and tone.
        _ => Formula {
            headroom: 2.2,
            asym: 0.015,
            knee: 1.0,
            width: 0.001,
        },
    }
}

impl Formula {
    #[inline]
    fn curve(&self, x: f32) -> f32 {
        // Both are cubic near zero (clean at low level); the round one
        // starts to bend earlier.
        let round = soft(x * 1.25) * 0.8;
        round + (soft(x) - round) * self.knee
    }

    #[inline]
    fn shape(&self, x: f32) -> f32 {
        let h = self.headroom;
        let a = self.asym;
        (self.curve(x / h + a) - self.curve(a)) * h
    }
}

/// The static settings that the slice loop turns into coefficients.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Voice {
    tape: usize,
    /// The speed as a position 0..2 (it glides between the three speeds).
    speed: f32,
    bias: f32,
    age: f32,
    comp: f32,
    sr: f32,
}

#[derive(Clone, Copy)]
struct Chan {
    pre: Biquad,
    de: Biquad,
    bump: Biquad,
    dip: Biquad,
    lowcut: Biquad,
    hf: Biquad,
    tone: Biquad,
    /// The hysteresis (play operator) state.
    mag: f32,
    delay: [f32; DELAY],
    hiss_lp: f32,
    hiss_hp: f32,
    noise: Noise,
}

impl Chan {
    fn new(seed: u32) -> Self {
        Chan {
            pre: Biquad::default(),
            de: Biquad::default(),
            bump: Biquad::default(),
            dip: Biquad::default(),
            lowcut: Biquad::default(),
            hf: Biquad::default(),
            tone: Biquad::default(),
            mag: 0.0,
            delay: [0.0; DELAY],
            hiss_lp: 0.0,
            hiss_hp: 0.0,
            noise: Noise::new(seed),
        }
    }
}

pub struct Tape {
    sr: f32,
    ch: Box<[Chan; 2]>,
    voice: Option<Voice>,
    /// The last Auto Gain calibration and what it was made for.
    calibrated: Option<((Voice, u32), f32)>,
    formula: Formula,
    /// The formula before a change of Tape, faded out over 20 ms.
    old_formula: Formula,
    ffade: f32,
    ffade_step: f32,
    /// The oversampling factor in use. A change of Quality fades the tape
    /// to the dry signal (5 ms), switches, and fades back, so the restart
    /// of the resampling filters is not heard as a click.
    os_now: usize,
    os_duck: f32,
    /// Hysteresis width and blend.
    width: f32,
    hyst: f32,
    in_gain: Ramp,
    level: Ramp,
    makeup: Ramp,
    out_gain: Ramp,
    mix: Ramp,
    // Compressor.
    env: f32,
    gr_db: f32,
    slow_db: f32,
    c_att: f32,
    c_rel_fast: f32,
    c_rel_slow: f32,
    c_rms: f32,
    threshold: f32,
    ratio: f32,
    // Wow & flutter.
    wpos: usize,
    /// The play head's oversampling, both channels side by side.
    os: Oversampler2,
    phase_w: f32,
    phase_f: f32,
    drift: f32,
    drift_noise: Noise,
    // Hiss.
    hiss_a: f32,
    /// Wow depth and hiss level fade in and out (no jump of the tape delay).
    wow_amt: Ramp,
    hiss_amt: Ramp,
    /// Age and Bias as they glide toward the knobs.
    age_s: f32,
    bias_s: f32,
    speed_s: f32,
    glide: f32,
    /// Peak reduction in the last block (dB), for the meter.
    pub reduction_db: f32,
}

impl Tape {
    pub fn new(sr: f32) -> Self {
        let mut t = Tape {
            sr,
            ch: Box::new([Chan::new(0x1234_5678), Chan::new(0x0bad_f00d)]),
            voice: None,
            calibrated: None,
            formula: formula(0),
            old_formula: formula(0),
            ffade: 1.0,
            ffade_step: 1.0,
            os_now: 0,
            os_duck: 1.0,
            width: 0.0,
            hyst: 0.0,
            in_gain: Ramp::new(1.0),
            level: Ramp::new(0.0),
            makeup: Ramp::new(0.0),
            out_gain: Ramp::new(1.0),
            mix: Ramp::new(1.0),
            env: 0.0,
            gr_db: 0.0,
            slow_db: 0.0,
            c_att: 0.0,
            c_rel_fast: 0.0,
            c_rel_slow: 0.0,
            c_rms: 0.0,
            threshold: 0.0,
            ratio: 1.0,
            wpos: 0,
            os: Oversampler2::new(),
            phase_w: 0.0,
            phase_f: 0.0,
            drift: 0.0,
            drift_noise: Noise::new(99),
            hiss_a: 0.0,
            wow_amt: Ramp::new(0.0),
            hiss_amt: Ramp::new(0.0),
            age_s: -1.0,
            bias_s: 0.0,
            speed_s: 1.0,
            glide: 1.0,
            reduction_db: 0.0,
        };
        t.set_rate(sr);
        t
    }

    pub fn set_rate(&mut self, sr: f32) {
        self.sr = sr;
        let ramp = (sr * 0.02) as u32;
        for r in [
            &mut self.in_gain,
            &mut self.level,
            &mut self.makeup,
            &mut self.out_gain,
            &mut self.mix,
        ] {
            r.set_len(ramp);
        }
        self.c_att = time_coef(sr, 12.0);
        self.c_rel_fast = time_coef(sr, 90.0);
        self.c_rel_slow = time_coef(sr, 900.0);
        self.c_rms = time_coef(sr, 8.0);
        self.hiss_a = time_coef(sr, 0.03);
        self.wow_amt.set_len((sr * 0.15) as u32);
        self.hiss_amt.set_len((sr * 0.05) as u32);
        self.glide = 1.0 - (-(SLICE as f32) / (0.03 * sr)).exp();
        self.ffade_step = 1.0 / (0.02 * sr);
        self.os_now = 0;
        self.os_duck = 1.0;
        self.voice = None;
        self.reset();
    }

    pub fn reset(&mut self) {
        for c in self.ch.iter_mut() {
            for b in [
                &mut c.pre,
                &mut c.de,
                &mut c.bump,
                &mut c.dip,
                &mut c.lowcut,
                &mut c.hf,
                &mut c.tone,
            ] {
                b.reset();
            }
            c.mag = 0.0;
            c.delay = [0.0; DELAY];
            c.hiss_lp = 0.0;
            c.hiss_hp = 0.0;
        }
        self.env = 0.0;
        self.gr_db = 0.0;
        self.slow_db = 0.0;
        self.wpos = 0;
        self.os.reset();
        self.wow_amt.reset(0.0);
        self.hiss_amt.reset(0.0);
        // The next block starts at its settings (no glide from the past).
        self.age_s = -1.0;
    }

    /// Redesign the filters and curves when the static settings change.
    fn configure(&mut self, v: Voice, oversample: usize) {
        self.os.set_factor(oversample);
        if self.voice == Some(v) {
            return;
        }
        let sr = v.sr;
        // Record/playback equalisation (NAB-like corners per speed).
        let sp = v.speed.clamp(0.0, 2.0);
        let ef = by_speed([2500.0, 3200.0, 6000.0], sp, true);
        let eg = by_speed([9.0, 7.0, 5.0], sp, false);
        // Head bump: frequency rises with speed, a small dip above it.
        let bf = by_speed([48.0, 75.0, 120.0], sp, true);
        let bg = by_speed([3.2, 2.6, 2.0], sp, false);
        // High-frequency loss: slower and older tape is darker.
        let hf = by_speed([12500.0, 18000.0, 22000.0], sp, true) * (1.0 - 0.62 * v.age);
        let bias = v.bias / 100.0;
        // Over-bias darkens and cleans; under-bias brightens a little.
        let tone_db = if bias > 0.0 { -4.0 * bias } else { -1.5 * bias };
        let f = formula(v.tape);
        // Under-bias widens the hysteresis (grit, crossover); over-bias
        // narrows it. Age adds a little.
        let under = if bias < 0.0 {
            1.0 - 8.0 * bias
        } else {
            1.0 - 0.8 * bias
        };
        self.width = f.width * under * (1.0 + 0.5 * v.age);
        self.hyst = (0.4 - 0.3 * bias).clamp(0.05, 1.0);
        if f != self.formula && self.voice.is_some() {
            // A new tape formula: fade from the old curve to the new.
            self.old_formula = self.formula;
            self.ffade = 0.0;
        }
        self.formula = f;
        for c in self.ch.iter_mut() {
            c.pre.design(Shape::HighShelf, sr, ef, 0.6, eg);
            c.de.design(Shape::HighShelf, sr, ef, 0.6, -eg);
            c.bump.design(Shape::Peak, sr, bf, 1.3, bg);
            c.dip.design(Shape::Peak, sr, bf * 2.3, 1.6, -0.35 * bg);
            c.lowcut.design(Shape::HighPass, sr, bf * 0.32, 0.6, 0.0);
            c.hf.design(Shape::LowPass, sr, hf, 0.62, 0.0);
            c.tone.design(Shape::HighShelf, sr, 7000.0, 0.7, tone_db);
        }
        // Compressor: more amount, lower threshold and a higher ratio.
        self.threshold = -8.0 - 18.0 * v.comp;
        self.ratio = 1.0 + 3.0 * v.comp;
        self.voice = Some(v);
    }

    /// The static gain change of the saturation for a typical signal, so
    /// Auto Gain can undo it (a two-cycle sine at -18 dBFS RMS).
    fn calibrate(&self, level: f32) -> f32 {
        let f = self.formula;
        let amp = db_to_gain(-18.0) * std::f32::consts::SQRT_2 * level;
        let n = 96;
        let mut mag = 0.0f32;
        let (mut si, mut so) = (0.0f32, 0.0f32);
        for i in 0..n * 3 {
            let x = amp * (2.0 * std::f32::consts::PI * i as f32 / n as f32).sin();
            let y = self.sat(&f, &mut mag, x);
            if i >= n {
                si += x * x;
                so += y * y;
            }
        }
        let tape = if so > 0.0 { (si / so).sqrt() } else { 1.0 };
        // The compressor's static reduction at a typical post-tape level.
        let over = (-14.0 - self.threshold).max(0.0);
        let comp_db = over * (1.0 - 1.0 / self.ratio) * 0.5;
        tape / level * db_to_gain(comp_db)
    }

    /// Hysteresis (a play operator, blended) followed by the tape curve.
    #[inline]
    fn sat(&self, f: &Formula, mag: &mut f32, x: f32) -> f32 {
        let w = self.width;
        *mag = mag.clamp(x - w, x + w);
        let h = x + (*mag - x) * self.hyst;
        f.shape(h)
    }

    /// Process a stereo block in place. `values` are the plain parameter
    /// values; `quality` is the oversampling factor to use.
    pub fn process(&mut self, values: &[f32], oversample: usize, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let drive = values[DRIVE] / 100.0;
        let voice = Voice {
            tape: values[TAPE] as usize,
            speed: values[SPEED].round().clamp(0.0, 2.0),
            bias: values[BIAS],
            age: values[AGE] / 100.0,
            comp: values[COMP] / 100.0,
            sr: self.sr,
        };
        if self.age_s < 0.0 {
            self.age_s = voice.age;
            self.bias_s = voice.bias;
            self.speed_s = voice.speed;
        }
        let level = record_level(drive);
        self.in_gain.set(db_to_gain(values[INPUT]));
        // Record level and makeup glide in dB (log2 units), so a big change
        // of Drive does not bulge the level halfway through the ramp.
        self.level.set(level.log2());
        let auto = values[AUTO_GAIN] >= 0.5;
        // The calibration runs a short sine through the curve as it is now
        // (it follows the glide), only when the settings that shape it change.
        if self.os_now == 0 {
            self.os_now = oversample;
        }
        self.configure(
            Voice {
                age: self.age_s,
                bias: self.bias_s,
                speed: self.speed_s,
                ..voice
            },
            self.os_now,
        );
        let key = (self.voice.unwrap_or(voice), level.to_bits());
        if self.calibrated.map(|(k, _)| k) != Some(key) {
            self.calibrated = Some((key, self.calibrate(level)));
        }
        let cal = self.calibrated.map(|(_, g)| g).unwrap_or(1.0);
        self.makeup
            .set(if auto { cal } else { 1.0 / level.sqrt() }.max(1e-6).log2());
        self.out_gain.set(db_to_gain(values[OUTPUT]));
        self.mix.set(values[MIX] / 100.0);
        let comp_on = voice.comp > 0.001;
        let wow = values[WOW] / 100.0;
        let hiss = values[HISS] / 100.0;
        // Wow up to ~1.1 ms of travel at 0.55 Hz, flutter ~0.1 ms at 7.3 Hz
        // (per unit of the faded Wow amount).
        let wow_depth = 0.0011 * self.sr;
        let flut_depth = (0.00009 + 0.0001 * voice.age) * self.sr;
        let dw = 0.55 / self.sr;
        let df = 7.3 / self.sr;
        self.wow_amt.set(wow);
        let hiss_gain = if hiss > 0.0 {
            db_to_gain(-86.0 + 36.0 * hiss + 3.0 - 3.0 * voice.speed)
        } else {
            0.0
        };
        self.hiss_amt.set(hiss_gain);
        let mut max_gr = 0.0f32;
        let mut i = 0;
        while i < n {
            let end = (i + SLICE).min(n);
            // The hysteresis moves sample by sample across the slice.
            let (w0, h0) = (self.width, self.hyst);
            // Age and Bias glide; the filters follow per slice.
            let g = self.glide;
            self.age_s += (voice.age - self.age_s) * g;
            self.bias_s += (voice.bias - self.bias_s) * g;
            if (voice.age - self.age_s).abs() < 1e-3 {
                self.age_s = voice.age;
            }
            if (voice.bias - self.bias_s).abs() < 0.1 {
                self.bias_s = voice.bias;
            }
            self.speed_s += (voice.speed - self.speed_s) * g;
            if (voice.speed - self.speed_s).abs() < 1e-3 {
                self.speed_s = voice.speed;
            }
            if self.os_now != oversample && self.os_duck <= 0.0 {
                self.os_now = oversample;
            }
            self.configure(
                Voice {
                    age: self.age_s,
                    bias: self.bias_s,
                    speed: self.speed_s,
                    ..voice
                },
                self.os_now,
            );
            let duck_step = if self.os_now != oversample {
                -1.0 / (0.005 * self.sr)
            } else {
                1.0 / (0.005 * self.sr)
            };
            let formula = self.formula;
            let old_formula = self.old_formula;
            let (w1, h1) = (self.width, self.hyst);
            let inv = 1.0 / (end - i) as f32;
            let wow_on = self.wow_amt.is_moving() || self.wow_amt.value() > 0.0;
            let hiss_on = self.hiss_amt.is_moving() || self.hiss_amt.value() > 0.0;
            for k in i..end {
                let t = (k + 1 - i) as f32 * inv;
                let (width, hyst) = (w0 + (w1 - w0) * t, h0 + (h1 - h0) * t);
                if self.ffade < 1.0 {
                    self.ffade = (self.ffade + self.ffade_step).min(1.0);
                }
                let ig = self.in_gain.next();
                let lv = fast_exp2(self.level.next());
                let mk = fast_exp2(self.makeup.next());
                let og = self.out_gain.next();
                let mx = self.mix.next();
                let dry = [l[k] * ig, r[k] * ig];
                let [c0, c1] = &mut *self.ch;
                let x = tick_pair(&mut c0.pre, &mut c1.pre, [dry[0] * lv, dry[1] * lv]);
                let mut mag = [self.ch[0].mag, self.ch[1].mag];
                let ff = self.ffade;
                let s = self.os.process(x, |c, v| {
                    let m = mag[c].clamp(v - width, v + width);
                    mag[c] = m;
                    let h = v + (m - v) * hyst;
                    if ff < 1.0 {
                        let a = old_formula.shape(h);
                        a + (formula.shape(h) - a) * ff
                    } else {
                        formula.shape(h)
                    }
                });
                let [c0, c1] = &mut *self.ch;
                c0.mag = mag[0];
                c1.mag = mag[1];
                // The channels' sections in pairs (the same sums as one
                // channel after the other).
                let mut v = tick_pair(&mut c0.de, &mut c1.de, s);
                v = tick_pair(&mut c0.bump, &mut c1.bump, v);
                v = tick_pair(&mut c0.dip, &mut c1.dip, v);
                v = tick_pair(&mut c0.lowcut, &mut c1.lowcut, v);
                v = tick_pair(&mut c0.hf, &mut c1.hf, v);
                let mut y = tick_pair(&mut c0.tone, &mut c1.tone, v);
                if comp_on {
                    // Stereo linked RMS detector, soft knee, two-stage release.
                    let p = 0.5 * (y[0] * y[0] + y[1] * y[1]);
                    self.env += self.c_rms * (p - self.env);
                    let lvl = 3.010_3 * fast_log2(self.env + 1e-12);
                    let over = lvl - self.threshold;
                    let knee = 6.0;
                    let target = if over <= -knee {
                        0.0
                    } else if over >= knee {
                        over * (1.0 - 1.0 / self.ratio)
                    } else {
                        let t = over + knee;
                        (1.0 - 1.0 / self.ratio) * t * t / (4.0 * knee)
                    };
                    if target > self.gr_db {
                        self.gr_db += self.c_att * (target - self.gr_db);
                    } else {
                        // Release faster when the slow tail is far below.
                        let rel = if self.gr_db - self.slow_db > 2.0 {
                            self.c_rel_fast
                        } else {
                            self.c_rel_slow
                        };
                        self.gr_db += rel * (target - self.gr_db);
                    }
                    self.slow_db += self.c_rel_slow * (self.gr_db - self.slow_db);
                    max_gr = max_gr.max(self.gr_db);
                    let g = fast_exp2(-self.gr_db * 0.166_096_4);
                    y[0] *= g;
                    y[1] *= g;
                }
                // The tape delay is always written, so Wow can fade in
                // from a fresh buffer at any time.
                let pos = self.wpos;
                self.wpos = (pos + 1) & (DELAY - 1);
                if wow_on {
                    let wa = self.wow_amt.next();
                    self.phase_w += dw;
                    if self.phase_w >= 1.0 {
                        self.phase_w -= 1.0;
                    }
                    self.phase_f += df;
                    if self.phase_f >= 1.0 {
                        self.phase_f -= 1.0;
                    }
                    self.drift += 0.0005 * (self.drift_noise.next() - self.drift);
                    let tau = std::f32::consts::TAU;
                    let m = wa
                        * (wow_depth
                            * (0.5 + 0.5 * (tau * self.phase_w).sin() + 0.35 * self.drift * 40.0)
                                .clamp(0.0, 1.2)
                            + flut_depth * (0.5 + 0.5 * (tau * self.phase_f).sin()));
                    for (c, yc) in y.iter_mut().enumerate() {
                        let ch = &mut self.ch[c];
                        ch.delay[pos] = *yc;
                        *yc = read_delay(&ch.delay, pos, m);
                    }
                } else {
                    self.ch[0].delay[pos] = y[0];
                    self.ch[1].delay[pos] = y[1];
                }
                if hiss_on {
                    let hiss_gain = self.hiss_amt.next();
                    for (c, yc) in y.iter_mut().enumerate() {
                        let ch = &mut self.ch[c];
                        let w = ch.noise.next();
                        ch.hiss_lp += self.hiss_a * (w - ch.hiss_lp);
                        let hp = ch.hiss_lp - ch.hiss_hp;
                        ch.hiss_hp += 0.01 * hp;
                        *yc += (w * 0.35 + hp) * hiss_gain;
                    }
                }
                let mx = if self.os_duck < 1.0 || duck_step < 0.0 {
                    self.os_duck = (self.os_duck + duck_step).clamp(0.0, 1.0);
                    mx * self.os_duck
                } else {
                    mx
                };
                l[k] = (dry[0] + (y[0] * mk - dry[0]) * mx) * og;
                r[k] = (dry[1] + (y[1] * mk - dry[1]) * mx) * og;
            }
            i = end;
        }
        self.reduction_db = if comp_on { max_gr } else { 0.0 };
    }

    /// Whether the machine makes sound on its own (hiss), so the host must
    /// not put it to sleep in silence.
    pub fn self_noise(values: &[f32]) -> bool {
        values[HISS] > 0.0
    }

    /// The level (dB) of the tape's saturation for a meter or LED: how much
    /// a -18 dBFS signal is bent, 0 when clean.
    pub fn bend_db(&self, values: &[f32]) -> f32 {
        let level = record_level(values[DRIVE] / 100.0);
        gain_to_db(self.calibrate(level) * level).max(0.0)
    }
}

/// log2 with an error below 3e-5 (a level detector needs far less).
#[inline]
fn fast_log2(x: f32) -> f32 {
    let bits = x.to_bits();
    let e = ((bits >> 23) & 0xff) as f32 - 127.0;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    // A quintic fit of log2(1 + t) on [0, 1): error below 3e-5.
    let t = m - 1.0;
    e + t
        * (1.441_825_1
            + t * (-0.708_674_9 + t * (0.415_397_8 + t * (-0.194_390_4 + t * 0.045_870_75))))
}

/// 2^x with a small error, for gains in the compressor.
#[inline]
fn fast_exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 126.0);
    let i = x.floor();
    let f = x - i;
    // A quartic fit of 2^f on [0, 1): relative error below 5e-6.
    let p = 1.0 + f * (0.693_018_56 + f * (0.241_405_25 + f * (0.052_072_97 + f * 0.013_494_05)));
    f32::from_bits(((i as i32 + 127) as u32) << 23) * p
}

/// A value from a per-speed table at a speed position 0..2, geometric for
/// frequencies, linear for gains.
fn by_speed(t: [f32; 3], s: f32, geometric: bool) -> f32 {
    let i = (s.floor() as usize).min(1);
    let f = s - i as f32;
    if geometric {
        t[i] * (t[i + 1] / t[i]).powf(f)
    } else {
        t[i] + (t[i + 1] - t[i]) * f
    }
}

/// The record level for a drive of 0..1: -6 dB .. +21 dB into the tape.
pub fn record_level(drive: f32) -> f32 {
    db_to_gain(-6.0 + 27.0 * drive)
}

/// A fractional delay read (cubic Hermite), `d` samples behind `pos`.
#[inline]
fn read_delay(buf: &[f32; DELAY], pos: usize, d: f32) -> f32 {
    let d = d.max(0.0);
    let di = d as usize;
    let frac = d - di as f32;
    let at = |k: usize| buf[(pos + DELAY * 2 - k) & (DELAY - 1)];
    let xm1 = at(di.saturating_sub(1).min(di)); // newer sample (or the current)
    let x0 = at(di);
    let x1 = at(di + 1);
    let x2 = at(di + 2);
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    ((c3 * frac + c2) * frac + c1) * frac + x0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::ParamInfo;

    fn defaults() -> Vec<f32> {
        PARAMS.iter().map(|p: &ParamInfo| p.default).collect()
    }

    fn sine(sr: f32, f: f32, db: f32, n: usize) -> Vec<f32> {
        let a = db_to_gain(db) * std::f32::consts::SQRT_2;
        (0..n)
            .map(|i| a * (std::f32::consts::TAU * f * i as f32 / sr).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len() as f64).sqrt() as f32
    }

    /// Amplitude of the k-th harmonic by a single DFT bin (f must fit whole cycles).
    fn harmonic(x: &[f32], sr: f32, f: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, v) in x.iter().enumerate() {
            let ph = std::f64::consts::TAU * f as f64 * i as f64 / sr as f64;
            re += *v as f64 * ph.cos();
            im += *v as f64 * ph.sin();
        }
        (2.0 * (re * re + im * im).sqrt() / x.len() as f64) as f32
    }

    fn run(values: &[f32], input: &[f32], os: usize) -> Vec<f32> {
        let mut t = Tape::new(48000.0);
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            t.process(values, os, a, b);
        }
        assert_eq!(l, r, "a mono signal stays mono without wow and hiss");
        l
    }

    #[test]
    fn auto_gain_keeps_the_level() {
        for tape in 0..3 {
            for drive in [0.0, 35.0, 70.0, 100.0] {
                let mut v = defaults();
                v[TAPE] = tape as f32;
                v[DRIVE] = drive;
                v[COMP] = 0.0;
                let x = sine(48000.0, 1000.0, -18.0, 48000);
                let y = run(&v, &x, 2);
                let d = gain_to_db(rms(&y[24000..]) / rms(&x[24000..]));
                assert!(d.abs() < 2.0, "tape {tape} drive {drive}: {d:+.2} dB");
            }
        }
    }

    #[test]
    fn more_drive_more_harmonics_and_warm_is_even() {
        let thd = |drive: f32, tape: f32| {
            let x = sine(
                48000.0,
                1000.0,
                if drive < 20.0 { -18.0 } else { -12.0 },
                48000,
            );
            let mut v = defaults();
            v[DRIVE] = drive;
            v[TAPE] = tape;
            v[COMP] = 0.0;
            let y = run(&v, &x, 4);
            let y = &y[24000..];
            let f1 = harmonic(y, 48000.0, 1000.0);
            let h2 = harmonic(y, 48000.0, 2000.0);
            let h3 = harmonic(y, 48000.0, 3000.0);
            (h2 / f1, h3 / f1)
        };
        let (lo2, lo3) = thd(0.0, 0.0);
        eprintln!("warm thd: drive 0: h2 {lo2:.4} h3 {lo3:.4}");
        assert!(
            lo2 + lo3 < 0.015,
            "low drive at nominal level is about 1 % like real tape"
        );
        let (hi2, hi3) = thd(90.0, 0.0);
        eprintln!("warm thd: drive 90: h2 {hi2:.4} h3 {hi3:.4}");
        assert!(hi2 + hi3 > 3.0 * (lo2 + lo3), "{lo2} {lo3} -> {hi2} {hi3}");
        assert!(hi2 > 0.003, "warm tape has a second harmonic: {hi2}");
        let (c2, c3) = thd(50.0, 2.0);
        let (w2, w3) = thd(50.0, 0.0);
        assert!(c2 + c3 < w2 + w3, "clean is cleaner than warm");
    }

    #[test]
    fn stable_on_silence_extremes_and_rates() {
        for sr in [44100.0, 48000.0, 96000.0, 192000.0] {
            let mut t = Tape::new(sr);
            let mut v = defaults();
            v[DRIVE] = 100.0;
            v[INPUT] = 18.0;
            v[COMP] = 100.0;
            v[WOW] = 100.0;
            v[AGE] = 100.0;
            v[BIAS] = -100.0;
            let mut l = sine(sr, 60.0, 6.0, 8192);
            let mut r = sine(sr, 9000.0, 6.0, 8192);
            t.process(&v, 4, &mut l, &mut r);
            assert!(l.iter().chain(&r).all(|s| s.is_finite() && s.abs() < 16.0));
            let mut z = vec![0.0; 48000];
            let mut z2 = vec![0.0; 48000];
            t.process(&v, 4, &mut z, &mut z2);
            assert!(
                z[47000..].iter().all(|s| s.abs() < 1e-3),
                "rings out at {sr}"
            );
        }
    }

    #[test]
    fn mix_zero_is_the_dry_signal() {
        let mut v = defaults();
        v[MIX] = 0.0;
        v[DRIVE] = 90.0;
        let x = sine(48000.0, 440.0, -10.0, 9600);
        let y = run(&v, &x, 2);
        // After the 20 ms ramp the output is the input.
        for (a, b) in x[2000..].iter().zip(&y[2000..]) {
            assert!((a - b).abs() < 1e-5);
        }
    }

    #[test]
    fn compression_reduces_loud_parts() {
        let mut v = defaults();
        v[COMP] = 100.0;
        v[AUTO_GAIN] = 0.0;
        let mut t = Tape::new(48000.0);
        let mut l = sine(48000.0, 200.0, -3.0, 24000);
        let mut r = l.clone();
        t.process(&v, 1, &mut l, &mut r);
        assert!(t.reduction_db > 3.0, "{}", t.reduction_db);
    }

    #[test]
    fn hiss_and_wow_only_when_asked() {
        let v = defaults();
        let y = run(&v, &vec![0.0; 4800], 2);
        assert!(y.iter().all(|s| *s == 0.0), "silent in, silent out");
        let mut v = defaults();
        v[HISS] = 100.0;
        let mut t = Tape::new(48000.0);
        let mut l = vec![0.0; 48000];
        let mut r = vec![0.0; 48000];
        t.process(&v, 1, &mut l, &mut r);
        let h = gain_to_db(rms(&l[24000..]));
        assert!((-70.0..-40.0).contains(&h), "hiss at {h:.1} dBFS");
        assert_ne!(l, r, "hiss is stereo");
    }

    #[test]
    fn fast_math_is_close() {
        for k in 1..2000 {
            let x = k as f32 * 0.0137;
            assert!((fast_log2(x) - x.log2()).abs() < 0.01, "log2 {x}");
        }
        for k in -400..400 {
            let x = k as f32 * 0.05;
            let rel = (fast_exp2(x) - x.exp2()).abs() / x.exp2();
            assert!(rel < 0.002, "exp2 {x}: {rel}");
        }
    }

    /// Seconds this thread has run on a CPU (Linux, in 10 ms ticks).
    fn thread_cpu() -> Option<f64> {
        let s = std::fs::read_to_string("/proc/thread-self/stat").ok()?;
        let rest = &s[s.rfind(')')? + 2..];
        let f: Vec<&str> = rest.split_whitespace().collect();
        let ticks: u64 = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
        Some(ticks as f64 / 100.0)
    }

    /// The cost per stereo sample stays small (run with --release). Timed
    /// on this thread's own CPU clock where Linux has one, so other builds
    /// on the machine do not make it look slower.
    #[test]
    fn cost_is_low() {
        let v = {
            let mut v = defaults();
            v[COMP] = 50.0;
            v[WOW] = 30.0;
            v
        };
        let mut t = Tape::new(48000.0);
        let mut l = sine(48000.0, 440.0, -12.0, 48000);
        let mut r = l.clone();
        let (wall, cpu) = (std::time::Instant::now(), thread_cpu());
        for _ in 0..30 {
            for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
                t.process(&v, 2, a, b);
            }
        }
        let secs = match (cpu, thread_cpu()) {
            (Some(a), Some(b)) if b > a => b - a,
            _ => wall.elapsed().as_secs_f64(),
        };
        // Thirty seconds of 48 kHz stereo audio; report the share of one core.
        eprintln!(
            "NIRUTAPE Mix quality: {:.2} % of a core",
            secs / 30.0 * 100.0
        );
        if !cfg!(debug_assertions) {
            assert!(secs < 1.5, "{secs} s for 30 s of audio");
        }
    }
}

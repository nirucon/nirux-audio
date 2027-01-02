//! The master section: the send effects (a dark 90s reverb, a BBD or
//! digital chorus, a tape delay), then the cassette master (wow, flutter,
//! hiss, saturation, generation loss), the master EQ, glue and limiter.
//!
//! The reverb, chorus, delay and tape are the suite's own engines
//! (NIRUVERB, NIRUFX, NIRUDELAY, NIRUTAPE from `niruaudio::engines`) run
//! with settings of their own; around the reverb a 90s unit's converters
//! (band-limited input, a 14-bit wet path) and the flutter and generation
//! loss of a cassette copied again and again.
use crate::params::*;
use niruaudio::engines::{echo, modfx, tape, verb};
use niruaudio::plugin::Transport;

/// One pole low-pass per channel.
#[derive(Clone, Copy, Default)]
struct Lp1 {
    a: f32,
    z: [f32; 2],
}
impl Lp1 {
    fn set(&mut self, sr: f32, hz: f32) {
        self.a = 1.0 - (-2.0 * std::f32::consts::PI * hz.min(sr * 0.49) / sr).exp();
    }
    #[inline]
    fn tick(&mut self, c: usize, x: f32) -> f32 {
        self.z[c] += self.a * (x - self.z[c]);
        self.z[c]
    }
}

/// The macros' effect on the master, computed once a block.
#[derive(Clone, Copy, Debug, Default)]
pub struct Macro {
    pub darkness: f32,
    pub age: f32,
    pub space: f32,
    pub motion: f32,
}

impl Macro {
    pub fn read(v: &[f32]) -> Macro {
        Macro {
            darkness: v[DARKNESS] * 0.01,
            age: v[AGE] * 0.01,
            space: v[SPACE] * 0.01,
            motion: v[MOTION] * 0.01,
        }
    }
    /// Multiplier of the reverb sends (Space 40 % is 1).
    pub fn send_gain(&self) -> f32 {
        (0.15 + self.space * 2.125).max(0.0)
    }
    /// Multiplier of the tape's wow, flutter and hiss (Age 25 % is 1).
    pub fn age_gain(&self) -> f32 {
        0.3 + self.age * 2.8
    }
}

pub struct Master {
    sr: f32,
    rev: Box<verb::reverb::Reverb>,
    rv: [f32; 19],
    rev_in: Lp1,
    cho: Box<modfx::fx::Fx>,
    cv: [f32; 19],
    dly: Box<echo::echo::Echo>,
    dv: [f32; 16],
    tape: Box<tape::tape::Tape>,
    tv: [f32; 13],
    /// Flutter: a short modulated delay.
    fl_buf: Vec<[f32; 2]>,
    fl_w: usize,
    fl_ph: f32,
    fl_ph2: f32,
    gen_lp: Lp1,
    gen_lp2: Lp1,
    hiss_rng: u32,
    hiss_lp: Lp1,
    eq_lo: crate::part::Shelf,
    eq_hi: crate::part::Shelf,
    dark_hi: crate::part::Shelf,
    glue_env: f32,
    lim_env: f32,
    /// The reverb's tail is live (the editor's torches, `tail_s`).
    pub rev_level: f32,
    pub reduction_db: f32,
    pub freeze: bool,
    /// Follows the music: the hiss is there only while something plays
    /// (and for a while after), so silence stays silent.
    sig_env: f32,
}

fn defaults<const N: usize>(p: &[niruaudio::param::ParamInfo]) -> [f32; N] {
    let mut a = [0.0; N];
    for (i, x) in a.iter_mut().enumerate() {
        *x = p.get(i).map(|q| q.default).unwrap_or(0.0);
    }
    a
}

impl Master {
    pub fn new(sr: f32) -> Master {
        let mut rv: [f32; 19] = defaults(&verb::params::PARAMS);
        rv[verb::params::MIX] = 100.0;
        rv[verb::params::OUTPUT] = 0.0;
        rv[verb::params::LOW_CUT] = 70.0;
        rv[verb::params::DUCKING] = 0.0;
        let mut cv: [f32; 19] = defaults(&modfx::params::PARAMS);
        cv[modfx::params::MIX] = 100.0;
        let mut dv: [f32; 16] = defaults(&echo::params::PARAMS);
        dv[echo::params::MODE] = echo::params::MODE_TAPE as f32;
        dv[echo::params::HEADS] = 0.0;
        dv[echo::params::SYNC] = 0.0;
        dv[echo::params::MIX] = 100.0;
        dv[echo::params::DUCKING] = 0.0;
        dv[echo::params::FREEZE] = 0.0;
        let mut tv: [f32; 13] = defaults(&tape::params::PARAMS);
        tv[tape::params::TAPE] = 0.0; // Warm
        tv[tape::params::SPEED] = 0.0; // 7.5 ips: a cassette's band
        tv[tape::params::MIX] = 100.0;
        tv[tape::params::QUALITY] = 0.0; // Eco: no oversampling
        tv[tape::params::AUTO_GAIN] = 1.0;
        let fl_len = ((0.012 * sr) as usize).next_power_of_two().max(64);
        let mut gen_lp = Lp1::default();
        gen_lp.set(sr, 16000.0);
        let mut gen_lp2 = Lp1::default();
        gen_lp2.set(sr, 16000.0);
        let mut hiss_lp = Lp1::default();
        hiss_lp.set(sr, 7000.0);
        let mut rev_in = Lp1::default();
        rev_in.set(sr, 9000.0);
        Master {
            sr,
            rev: Box::new(verb::reverb::Reverb::new(sr)),
            rv,
            rev_in,
            cho: Box::new(modfx::fx::Fx::new(sr)),
            cv,
            dly: Box::new(echo::echo::Echo::new(sr)),
            dv,
            tape: Box::new(tape::tape::Tape::new(sr)),
            tv,
            fl_buf: vec![[0.0; 2]; fl_len],
            fl_w: 0,
            fl_ph: 0.0,
            fl_ph2: 0.0,
            gen_lp,
            gen_lp2,
            hiss_rng: 0x1357_9bdf,
            hiss_lp,
            eq_lo: Default::default(),
            eq_hi: Default::default(),
            dark_hi: Default::default(),
            glue_env: 0.0,
            lim_env: 1.0,
            rev_level: 0.0,
            reduction_db: 0.0,
            freeze: false,
            sig_env: 0.0,
        }
    }

    pub fn reset(&mut self) {
        let sr = self.sr;
        *self = Master::new(sr);
    }

    /// Seconds the sound rings on after the last note (the reverb, the
    /// delay's echoes).
    pub fn tail_s(&self, v: &[f32]) -> f32 {
        let rev = v[REV_TIME] * 0.001 * 1.6;
        let fb = v[DLY_FEEDBACK] * 0.01;
        let dly = if fb > 0.01 {
            v[DLY_TIME] * 0.001 * (60.0 / (1.0 - fb.min(0.95) + 0.05)).min(30.0) * 0.2
        } else {
            0.0
        };
        rev.max(dly) + 0.5
    }

    fn set(&mut self, v: &[f32], mac: &Macro, t: &Transport) {
        use verb::params as rp;
        // Hall, Cathedral, Cavern (NIRUVERB's Abyss), Dungeon (its Cave).
        let (space, size, early) = match v[REV_TYPE] as usize {
            0 => (3.0, 60.0, 45.0),
            1 => (4.0, 75.0, 40.0),
            2 => (6.0, 85.0, 30.0),
            _ => (5.0, 45.0, 75.0),
        };
        let time = v[REV_TIME] * (0.55 + mac.space * 1.125);
        let tone = (v[REV_TONE] * 0.01 - (mac.darkness - 0.25) * 0.5).clamp(0.0, 1.0);
        self.rv[rp::SPACE] = space;
        self.rv[rp::SIZE] = (size + (mac.space - 0.4) * 40.0).clamp(0.0, 100.0);
        self.rv[rp::EARLY] = early;
        self.rv[rp::DECAY] = time.clamp(200.0, 60000.0);
        self.rv[rp::PREDELAY] = v[REV_PREDELAY];
        self.rv[rp::HIGH_CUT] = (1500.0 * 2f32.powf(tone * 3.5)).min(18000.0);
        self.rv[rp::HIGH_DECAY] = (20.0 + 60.0 * tone).clamp(5.0, 100.0);
        self.rv[rp::MODULATION] = (20.0 + mac.motion * 60.0).min(100.0);
        self.rv[rp::FREEZE] = if v[REV_FREEZE] >= 0.5 { 1.0 } else { 0.0 };
        self.freeze = v[REV_FREEZE] >= 0.5;
        self.rev_in.set(self.sr, 4000.0 + 8000.0 * tone);
        // Chorus: BBD (NIRUFX's vintage chorus) or digital (its modern
        // ensemble).
        use modfx::params as cp;
        let bbd = v[CHO_TYPE] < 0.5;
        self.cv[cp::MODE] = if bbd {
            cp::CHORUS as f32
        } else {
            cp::ENSEMBLE as f32
        };
        self.cv[cp::CHARACTER] = if bbd { 1.0 } else { 0.0 };
        self.cv[cp::RATE] = v[CHO_RATE];
        self.cv[cp::DEPTH] = (v[CHO_DEPTH] * (0.5 + mac.motion * 2.5)).clamp(0.0, 100.0);
        // Delay: tape, one head.
        use echo::params as ep;
        let sync = v[DLY_SYNC] as usize;
        let ms = if sync == 0 || sync >= DELAY_BEATS.len() {
            v[DLY_TIME]
        } else {
            (DELAY_BEATS[sync] * 60_000.0 / t.bpm()) as f32
        };
        self.dv[ep::TIME] = ms.clamp(ep::MIN_MS, ep::MAX_MS);
        self.dv[ep::FEEDBACK] = v[DLY_FEEDBACK];
        let dt = v[DLY_TONE] * 0.01;
        self.dv[ep::HIGH_CUT] = 1500.0 * 2f32.powf(dt * 3.0);
        self.dv[ep::AGE] = (20.0 + mac.age * 80.0).min(100.0);
        self.dv[ep::WOW] = (mac.motion * 100.0).min(100.0);
        // The cassette.
        use tape::params as tp;
        let ag = mac.age_gain();
        self.tv[tp::DRIVE] = v[TAPE_SAT];
        self.tv[tp::WOW] = (v[TAPE_WOW] * ag).min(100.0);
        self.tv[tp::HISS] = 0.0;
        self.tv[tp::AGE] = (mac.age * 100.0).min(100.0);
        let gen = v[TAPE_GEN] as usize;
        let cut = [15000.0, 11000.0, 8000.0, 6000.0][gen.min(3)]
            * (1.0 - 0.25 * (mac.age - 0.25).max(0.0));
        self.gen_lp.set(self.sr, cut);
        self.gen_lp2.set(self.sr, cut * 1.2);
        let dk = -(mac.darkness - 0.25) * 10.0;
        self.dark_hi.set(self.sr, 3500.0, dk.clamp(-9.0, 4.0), true);
        self.eq_lo.set(self.sr, 120.0, v[EQ_LOW], false);
        self.eq_hi.set(self.sr, 6000.0, v[EQ_HIGH], true);
    }

    #[inline]
    fn white(&mut self) -> f32 {
        self.hiss_rng ^= self.hiss_rng << 13;
        self.hiss_rng ^= self.hiss_rng >> 17;
        self.hiss_rng ^= self.hiss_rng << 5;
        (self.hiss_rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// Run the sends into the mix (`l`, `r` hold the dry parts), then the
    /// master chain over it. `rev`, `cho`, `dly` are the send buses, used
    /// as scratch.
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        v: &[f32],
        mac: &Macro,
        t: &Transport,
        l: &mut [f32],
        r: &mut [f32],
        rev: (&mut [f32], &mut [f32]),
        cho: (&mut [f32], &mut [f32]),
        dly: (&mut [f32], &mut [f32]),
    ) {
        let n = l.len().min(r.len());
        self.set(v, mac, t);
        let db = |x: f32| {
            if x <= -59.9 {
                0.0
            } else {
                10f32.powf(x / 20.0)
            }
        };
        // The chorus and delay feed the reverb a little, as on a 90s unit.
        let (cl, cr) = cho;
        let (dl, dr) = dly;
        let (rl, rr) = rev;
        let cg = db(v[CHO_RETURN]);
        if cg > 0.0 {
            self.cho.process(&self.cv, t, &mut cl[..n], &mut cr[..n]);
            for i in 0..n {
                l[i] += cl[i] * cg;
                r[i] += cr[i] * cg;
                rl[i] += 0.2 * (cl[i] + cr[i]) * cg;
                rr[i] += 0.2 * (cl[i] + cr[i]) * cg;
            }
        }
        let dg = db(v[DLY_RETURN]);
        if dg > 0.0 {
            self.dly
                .process(&self.dv, t.bpm(), &mut dl[..n], &mut dr[..n]);
            for i in 0..n {
                l[i] += dl[i] * dg;
                r[i] += dr[i] * dg;
                rl[i] += 0.25 * dl[i] * dg;
                rr[i] += 0.25 * dr[i] * dg;
            }
        }
        let rg = db(v[REV_RETURN]);
        if rg > 0.0 {
            // A 90s unit's input: band-limited, words of 14 bits.
            const Q: f32 = 8192.0;
            for i in 0..n {
                rl[i] = (self.rev_in.tick(0, rl[i]) * Q).round() / Q;
                rr[i] = (self.rev_in.tick(1, rr[i]) * Q).round() / Q;
            }
            self.rev.process(&self.rv, None, &mut rl[..n], &mut rr[..n]);
            let mut pk = 0.0f32;
            for i in 0..n {
                l[i] += rl[i] * rg;
                r[i] += rr[i] * rg;
                pk = pk.max(rl[i].abs());
            }
            self.rev_level = self.rev_level * 0.9 + pk * 0.1;
        }
        // ---- the cassette
        if v[TAPE_ON] >= 0.5 {
            self.tape.process(&self.tv, 1, &mut l[..n], &mut r[..n]);
            let ag = mac.age_gain();
            let fl = (v[TAPE_FLUTTER] * 0.01 * ag).min(2.0);
            let hiss = v[TAPE_HISS] * 0.01 * ag;
            let gen = v[TAPE_GEN] as usize;
            let hiss_g = 10f32.powf((-66.0 + gen as f32 * 4.0) / 20.0) * hiss * 1.6;
            let len = self.fl_buf.len();
            let mask = len - 1;
            let base = 0.004 * self.sr;
            let depth = 0.00025 * self.sr * fl;
            let (f1, f2) = (9.5 / self.sr, 14.3 / self.sr);
            let env_fall = (-1.0 / (1.5 * self.sr)).exp();
            for i in 0..n {
                let mut a = l[i];
                let mut b = r[i];
                if fl > 0.001 {
                    self.fl_buf[self.fl_w] = [a, b];
                    self.fl_ph = (self.fl_ph + f1).fract();
                    self.fl_ph2 = (self.fl_ph2 + f2).fract();
                    let m = (self.fl_ph * std::f32::consts::TAU).sin() * 0.7
                        + (self.fl_ph2 * std::f32::consts::TAU).sin() * 0.3;
                    let d = base + depth * m;
                    let rp = self.fl_w as f32 - d;
                    let rp = if rp < 0.0 { rp + len as f32 } else { rp };
                    let i0 = rp as usize & mask;
                    let fr = rp - rp.floor();
                    let x0 = self.fl_buf[i0];
                    let x1 = self.fl_buf[(i0 + 1) & mask];
                    a = x0[0] + (x1[0] - x0[0]) * fr;
                    b = x0[1] + (x1[1] - x0[1]) * fr;
                    self.fl_w = (self.fl_w + 1) & mask;
                }
                // Generation loss: each copy duller.
                if gen > 0 || mac.age > 0.3 {
                    a = self.gen_lp2.tick(0, self.gen_lp.tick(0, a));
                    b = self.gen_lp2.tick(1, self.gen_lp.tick(1, b));
                }
                let x = a.abs().max(b.abs());
                self.sig_env = if x > self.sig_env {
                    x
                } else {
                    self.sig_env * env_fall
                };
                if hiss_g > 0.0 && self.sig_env > 1e-5 {
                    let hiss_g = hiss_g * (self.sig_env * 30.0).min(1.0);
                    let h1 = self.white();
                    let h2 = self.white();
                    a += self.hiss_lp.tick(0, h1) * hiss_g;
                    b += self.hiss_lp.tick(1, h2) * hiss_g;
                }
                l[i] = a;
                r[i] = b;
            }
        }
        // ---- EQ, glue, limiter
        let glue = v[GLUE] * 0.01;
        let thr = 10f32.powf((-6.0 - glue * 18.0) / 20.0);
        let ratio = 1.0 + glue * 3.0;
        let att = 1.0 - (-1.0 / (0.01 * self.sr)).exp();
        let relc = 1.0 - (-1.0 / (0.25 * self.sr)).exp();
        let master = db(v[MASTER]);
        let limit = v[LIMITER] >= 0.5;
        let lim_rel = 1.0 - (-1.0 / (0.08 * self.sr)).exp();
        let mut deepest = 1.0f32;
        for i in 0..n {
            let mut gain_now = 1.0f32;
            let mut a = self
                .dark_hi
                .tick(0, self.eq_hi.tick(0, self.eq_lo.tick(0, l[i])));
            let mut b = self
                .dark_hi
                .tick(1, self.eq_hi.tick(1, self.eq_lo.tick(1, r[i])));
            if glue > 0.001 {
                let x = a.abs().max(b.abs());
                let k = if x > self.glue_env { att } else { relc };
                self.glue_env += (x - self.glue_env) * k;
                let g = if self.glue_env > thr {
                    (thr / self.glue_env).powf(1.0 - 1.0 / ratio)
                } else {
                    1.0
                };
                a *= g;
                b *= g;
                gain_now = g;
            }
            a *= master;
            b *= master;
            if limit {
                let x = a.abs().max(b.abs());
                let want = if x > 0.93 { 0.93 / x } else { 1.0 };
                if want < self.lim_env {
                    self.lim_env = want;
                } else {
                    self.lim_env += (want - self.lim_env) * lim_rel;
                }
                a *= self.lim_env;
                b *= self.lim_env;
                gain_now *= self.lim_env;
                // The last safety: a soft ceiling just under 0 dB.
                a = niruaudio::engines::synth::dsp::ceiling(a, 0.98, 0.05);
                b = niruaudio::engines::synth::dsp::ceiling(b, 0.98, 0.05);
            }
            deepest = deepest.min(gain_now);
            l[i] = a;
            r[i] = b;
        }
        self.reduction_db = -20.0 * deepest.max(1e-6).log10();
    }
}

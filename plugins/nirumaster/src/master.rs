//! The mastering chain, in order:
//!
//! EQ (minimum or linear phase) -> multiband compressor -> glue
//! compressor -> saturation (2x oversampled) -> stereo -> true-peak
//! limiter -> dither -> meters -> compare (level matched or bypass)
//!
//! Every section can be switched off; switching crossfades over 10 to 30
//! ms, and a section that is off costs nothing. The latency is fixed for
//! an instance: the limiter's look-ahead, the saturation's oversampler
//! (also while it is off, through a plain delay) and, in Linear phase,
//! the FIR. Controls are read in chunks of 32 samples.
use crate::dither::Dither;
use crate::dynamics::{Glue, Multiband};
use crate::eq::{EqSettings, MinEq};
use crate::filters::{Fade, Smooth};
use crate::limiter::Limiter;
use crate::linear::LinearEq;
use crate::loudness::{lufs, Level, Meter};
use crate::params::*;
use crate::saturation::{Saturation, OS_DELAY};
use crate::stereo::Stereo;
use niruaudio::shared::AtomicF32;

const CHUNK: usize = 32;

/// The scope slots shared with the editor.
pub mod scope {
    pub const MOMENTARY: usize = 0;
    pub const SHORT: usize = 1;
    pub const INTEGRATED: usize = 2;
    pub const LRA: usize = 3;
    pub const TP_MAX: usize = 4;
    pub const TP: usize = 5;
    pub const CORR: usize = 6;
    pub const GR_GLUE: usize = 7;
    pub const GR_LIM: usize = 8;
    /// Three slots, low to high.
    pub const GR_MB: usize = 9;
    pub const MATCH_DB: usize = 12;
    /// Counts meter readings (10 a second while audio runs).
    pub const FRAME: usize = 13;
    /// The editor bumps this to reset the meters.
    pub const RESET: usize = 14;
    pub const SECONDS: usize = 15;
    pub const LATENCY_MS: usize = 16;
    /// Short-term loudness history: one value every half second.
    pub const HIST_POS: usize = 17;
    pub const HIST: usize = 18;
    pub const HIST_LEN: usize = 120;
    pub const LEN: usize = HIST + HIST_LEN;
}

fn on(v: f32) -> f32 {
    if v >= 0.5 {
        1.0
    } else {
        0.0
    }
}

pub struct Master {
    sr: f32,
    linear: Option<Box<LinearEq>>,
    min_eq: MinEq,
    eq_on: Fade,
    mb: Multiband,
    mb_on: Fade,
    glue: Glue,
    glue_on: Fade,
    sat: Saturation,
    stereo: Stereo,
    st_on: Fade,
    limiter: Limiter,
    dither: Dither,
    pub meter: Meter,
    in_level: Level,
    out_level: Level,
    match_gain: Smooth,
    match_t: f32,
    cmp_match: Fade,
    cmp_bypass: Fade,
    dry: Vec<[f32; 2]>,
    dry_pos: usize,
    latency: usize,
    readings: u32,
    reset_seen: f32,
    started: bool,
}

impl Master {
    /// `linear`: the EQ's phase mode, fixed for the instance (it sets the
    /// latency).
    pub fn new(sr: f32, linear: bool) -> Self {
        let limiter = Limiter::new(sr);
        let lin = linear.then(|| Box::new(LinearEq::new(sr)));
        let latency = limiter.latency() + OS_DELAY + lin.as_ref().map(|l| l.latency()).unwrap_or(0);
        let g = 1.0 - (-1.0 / (0.3 * sr)).exp();
        Master {
            sr,
            linear: lin,
            min_eq: MinEq::new(sr),
            eq_on: Fade::new(1.0, sr, 10.0),
            mb: Multiband::new(sr),
            mb_on: Fade::new(0.0, sr, 20.0),
            glue: Glue::new(sr),
            glue_on: Fade::new(0.0, sr, 20.0),
            sat: Saturation::new(sr),
            stereo: Stereo::new(sr),
            st_on: Fade::new(1.0, sr, 10.0),
            limiter,
            dither: Dither::new(sr),
            meter: Meter::new(sr, 2),
            in_level: Level::new(sr, 3.0),
            out_level: Level::new(sr, 3.0),
            match_gain: Smooth::new(1.0, g),
            match_t: 1.0,
            cmp_match: Fade::new(0.0, sr, 20.0),
            cmp_bypass: Fade::new(0.0, sr, 20.0),
            dry: vec![[0.0; 2]; latency.max(1)],
            dry_pos: 0,
            latency,
            readings: 0,
            reset_seen: 0.0,
            started: false,
        }
    }

    pub fn is_linear(&self) -> bool {
        self.linear.is_some()
    }

    pub fn latency(&self) -> usize {
        self.latency
    }

    pub fn reset(&mut self) {
        if let Some(l) = self.linear.as_mut() {
            l.reset();
        }
        self.min_eq.reset();
        self.mb.reset();
        self.glue.reset();
        self.sat.reset();
        self.stereo.reset();
        self.limiter.reset();
        self.dither.reset();
        self.meter.reset();
        self.in_level.reset();
        self.out_level.reset();
        self.dry.fill([0.0; 2]);
        self.dry_pos = 0;
        self.started = false;
    }

    /// Reset the integrated loudness, LRA and true peak hold.
    pub fn reset_meters(&mut self) {
        self.meter.reset();
    }

    /// Set every smoothed value to its target and design the filters for
    /// `v` (at creation, so the first block does no extra work).
    pub fn prepare(&mut self, v: &[f32]) {
        self.jump(v);
    }

    /// Set every smoothed value to its target (start of playback).
    fn jump(&mut self, v: &[f32]) {
        let eq = EqSettings::from_values(v);
        self.min_eq.jump(&eq);
        if let Some(l) = self.linear.as_mut() {
            l.design_now(&if v[EQ_ON] >= 0.5 {
                eq
            } else {
                EqSettings::FLAT
            });
        }
        self.eq_on.set(on(v[EQ_ON]));
        self.mb.jump(v);
        self.mb_on.set(on(v[MB_ON]));
        self.glue.jump(v);
        self.glue_on.set(on(v[GLUE_ON]));
        self.sat.jump(v);
        self.stereo.jump(v);
        self.st_on.set(on(v[ST_ON]));
        self.limiter.jump(v);
        let c = v[COMPARE].round() as usize;
        self.cmp_match.set(if c > 0 { 1.0 } else { 0.0 });
        self.cmp_bypass.set(if c == 2 { 1.0 } else { 0.0 });
        self.started = true;
    }

    fn control(&mut self, v: &[f32], n: usize) {
        let eq = EqSettings::from_values(v);
        if let Some(l) = self.linear.as_mut() {
            l.step(
                &if v[EQ_ON] >= 0.5 {
                    eq
                } else {
                    EqSettings::FLAT
                },
                n,
            );
        } else if v[EQ_ON] >= 0.5 || self.eq_on.v > 0.0 {
            self.min_eq.update(&eq);
        }
        if v[MB_ON] >= 0.5 || self.mb_on.v > 0.0 {
            self.mb.update(v);
        }
        if v[GLUE_ON] >= 0.5 || self.glue_on.v > 0.0 {
            self.glue.update(v);
        }
        self.sat.update(v);
        self.stereo.update(v);
        self.limiter.update(v);
        // The level match: the processed output brought to the input's
        // loudness (frozen while either side is too quiet to tell).
        let (i, o) = (self.in_level.ms, self.out_level.ms);
        if lufs(i) > -60.0 && lufs(o) > -70.0 {
            self.match_t = ((i / o).sqrt() as f32).clamp(0.063, 16.0);
        }
    }

    /// Process a block in place. `scope` receives the meters.
    pub fn process(
        &mut self,
        v: &[f32],
        l: &mut [f32],
        r: &mut [f32],
        scope: Option<&[AtomicF32]>,
    ) {
        if !self.started {
            self.jump(v);
        }
        if let Some(s) = scope {
            if s.len() >= scope::LEN {
                let want = s[scope::RESET].get();
                if want != self.reset_seen {
                    self.reset_seen = want;
                    self.meter.reset();
                }
            }
        }
        let n = l.len().min(r.len());
        let bits = match v[DITHER].round() as usize {
            1 => 24,
            2 => 16,
            _ => 0,
        };
        let shape = v[DITHER_SHAPE] >= 0.5;
        let compare = v[COMPARE].round() as usize;
        let (t_eq, t_mb, t_glue, t_st) = (on(v[EQ_ON]), on(v[MB_ON]), on(v[GLUE_ON]), on(v[ST_ON]));
        let sat_on = v[SAT_ON] >= 0.5;
        let t_match = if compare > 0 { 1.0 } else { 0.0 };
        let t_bypass = if compare == 2 { 1.0 } else { 0.0 };
        let mut start = 0;
        while start < n {
            let end = (start + CHUNK).min(n);
            self.control(v, end - start);
            for i in start..end {
                let (xl, xr) = (l[i], r[i]);
                // The dry signal, delayed like the chain.
                let p = self.dry_pos;
                let [dl, dr] = self.dry[p];
                self.dry[p] = [xl, xr];
                self.dry_pos = (p + 1) % self.dry.len();
                // 1. EQ
                let (mut a, mut b) = if let Some(lin) = self.linear.as_mut() {
                    let (a, b) = lin.tick(xl, xr);
                    (a as f64, b as f64)
                } else {
                    let (x, y) = (xl as f64, xr as f64);
                    let was = self.eq_on.v;
                    let w = self.eq_on.next(t_eq);
                    if w > 0.0 {
                        if was == 0.0 {
                            self.min_eq.reset();
                        }
                        let (ea, eb) = self.min_eq.tick(x, y);
                        let w = w as f64;
                        (x + (ea - x) * w, y + (eb - y) * w)
                    } else {
                        (x, y)
                    }
                };
                // 2. Multiband
                let was = self.mb_on.v;
                let w = self.mb_on.next(t_mb);
                if w > 0.0 {
                    if was == 0.0 {
                        self.mb.reset();
                    }
                    let (ma, mb) = self.mb.tick(a, b);
                    let w = w as f64;
                    a += (ma - a) * w;
                    b += (mb - b) * w;
                }
                // 3. Glue
                let was = self.glue_on.v;
                let w = self.glue_on.next(t_glue);
                if w > 0.0 {
                    if was == 0.0 {
                        self.glue.reset();
                    }
                    let (ga, gb) = self.glue.tick(a, b);
                    let w = w as f64;
                    a += (ga - a) * w;
                    b += (gb - b) * w;
                }
                // 4. Saturation (always the same delay).
                let (sa, sb) = self.sat.tick(sat_on, a as f32, b as f32);
                let (mut a, mut b) = (sa as f64, sb as f64);
                // 5. Stereo
                let was = self.st_on.v;
                let w = self.st_on.next(t_st);
                if w > 0.0 {
                    if was == 0.0 {
                        self.stereo.reset();
                    }
                    let (pa, pb) = self.stereo.tick(a, b);
                    let w = w as f64;
                    a += (pa - a) * w;
                    b += (pb - b) * w;
                }
                // 6. Limiter
                let (a, b) = self.limiter.tick(a as f32, b as f32);
                // 7. Dither
                let (a, b) = self.dither.tick(bits, shape, a, b);
                // 8. Meters
                self.meter.tick(a, b);
                self.out_level.tick(a, b);
                self.in_level.tick(dl, dr);
                // 9. Compare
                let fm = self.cmp_match.next(t_match);
                let fb = self.cmp_bypass.next(t_bypass);
                let g = self.match_gain.next(self.match_t);
                let gm = 1.0 + (g - 1.0) * fm;
                let (oa, ob) = (a * gm, b * gm);
                if fb >= 1.0 {
                    // Bypass: exactly the dry signal.
                    l[i] = dl;
                    r[i] = dr;
                } else {
                    l[i] = oa + (dl - oa) * fb;
                    r[i] = ob + (dr - ob) * fb;
                }
                if self.meter.fresh {
                    self.meter.fresh = false;
                    if let Some(s) = scope {
                        self.publish(s);
                    }
                }
            }
            start = end;
        }
    }

    fn publish(&mut self, s: &[AtomicF32]) {
        if s.len() < scope::LEN {
            return;
        }
        let rd = self.meter.reading;
        s[scope::MOMENTARY].set(rd.momentary);
        s[scope::SHORT].set(rd.short_term);
        s[scope::INTEGRATED].set(rd.integrated);
        s[scope::LRA].set(rd.lra);
        s[scope::TP_MAX].set(rd.true_peak_max);
        s[scope::TP].set(rd.true_peak);
        s[scope::CORR].set(rd.correlation);
        s[scope::SECONDS].set(rd.seconds);
        s[scope::GR_GLUE].set(self.glue.peak_gr * self.glue_on.v);
        s[scope::GR_LIM].set(self.limiter.peak_gr);
        for k in 0..3 {
            s[scope::GR_MB + k].set(self.mb.peak_gr[k] * self.mb_on.v);
            self.mb.peak_gr[k] = 0.0;
        }
        self.glue.peak_gr = 0.0;
        self.limiter.peak_gr = 0.0;
        s[scope::MATCH_DB].set(niruaudio::dsp::gain_to_db(self.match_gain.v));
        s[scope::LATENCY_MS].set(self.latency as f32 * 1000.0 / self.sr);
        self.readings = self.readings.wrapping_add(1);
        s[scope::FRAME].set((self.readings % 1_000_000) as f32);
        if self.readings % 5 == 0 {
            let pos = s[scope::HIST_POS].get() as usize;
            s[scope::HIST + pos % scope::HIST_LEN].set(rd.short_term);
            s[scope::HIST_POS].set(((pos + 1) % (8000 * scope::HIST_LEN)) as f32);
        }
    }
}

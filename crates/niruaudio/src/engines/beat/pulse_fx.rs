//! PULSE FX: the drum bus of NIRUDAMB's rhythm channel, lo-fi and vintage.
//!
//! In order: transient softening (distant drums), saturation (tape or
//! tube), a vintage sampler (12 or 8 bits, 26, 22 or 11 kHz with the dull
//! filter in front and the aliasing after), bitcrush and decimate, cassette
//! wear (wow, flutter, dropouts, dull highs; no crackle), a lo-fi
//! compressor from glue to pump, a resonant low pass with a tempo sweep and
//! a short room. Every stage is skipped at 0 and fades in and out (no
//! clicks), and nothing allocates after `new`.
use super::inst::Svf;
use crate::dsp::Noise;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, Default)]
pub struct PulseFxParams {
    /// 0 tape, 1 tube.
    pub sat_kind: usize,
    /// 0..1.
    pub sat: f32,
    /// 0 off, 1 12-bit, 2 8-bit.
    pub bits: usize,
    /// 0 off, 1 26 kHz, 2 22 kHz, 3 11 kHz.
    pub rate: usize,
    /// 0..1: cassette wow, flutter, dropouts and dull highs.
    pub wear: f32,
    /// 0..1: glue to pumping.
    pub pump: f32,
    /// 0..1: bitcrush and decimate.
    pub crush: f32,
    /// 0..1, 1 open.
    pub cutoff: f32,
    /// 0..1.
    pub reso: f32,
    /// 0..1: how far the tempo sweep closes the filter.
    pub sweep: f32,
    /// The sweep's period in quarter notes.
    pub sweep_beats: f64,
    /// 0..1: a short room.
    pub room: f32,
    /// 0..1: transient softening.
    pub soften: f32,
}

/// Sampler rates (Hz) of `PulseFxParams::rate`.
pub const SAMPLER_RATES: [f32; 4] = [0.0, 26_040.0, 22_050.0, 11_025.0];
/// Sampler bits of `PulseFxParams::bits`.
pub const SAMPLER_BITS: [f32; 3] = [0.0, 12.0, 8.0];

/// A per-sample glide toward a target (no zipper).
#[derive(Clone, Copy, Debug, Default)]
struct Smooth {
    v: f32,
    k: f32,
}

impl Smooth {
    fn new(sr: f32, ms: f32) -> Self {
        Smooth {
            v: 0.0,
            k: 1.0 - (-1.0 / (ms * 0.001 * sr)).exp(),
        }
    }
    #[inline]
    fn next(&mut self, t: f32) -> f32 {
        self.v += (t - self.v) * self.k;
        if (self.v - t).abs() < 1e-6 {
            self.v = t;
        }
        self.v
    }
}

/// Room sizes in samples at 48 kHz (Schroeder: four combs, two all-passes).
const COMBS: [usize; 4] = [1117, 1277, 1423, 1559];
const APS: [usize; 2] = [347, 113];
const ROOM_SPREAD: usize = 23;
/// Cassette delay line: the longest delay the wow and flutter reach.
const WEAR_MAX_S: f32 = 0.012;

struct Line {
    buf: Vec<f32>,
    at: usize,
    len: usize,
}

impl Line {
    fn new(cap: usize) -> Self {
        Line {
            buf: vec![0.0; cap.max(2)],
            at: 0,
            len: cap.max(2),
        }
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.at = 0;
    }
}

struct Channel {
    // Soften.
    fast: f32,
    slow: f32,
    soft_lp: f32,
    // Saturation tone (tape rolls the top a little).
    sat_lp: f32,
    // Sampler.
    pre: [Svf; 2],
    hold: f32,
    phase: f32,
    // Crush.
    c_hold: f32,
    c_phase: f32,
    // Wear.
    wear_line: Line,
    wear_lp: [f32; 2],
    // Filter.
    filt: Svf,
    // Room.
    combs: [Line; 4],
    comb_lp: [f32; 4],
    aps: [Line; 2],
}

impl Channel {
    fn new(sr: f32, spread: usize) -> Self {
        let scale = sr / 48000.0;
        Channel {
            fast: 0.0,
            slow: 0.0,
            soft_lp: 0.0,
            sat_lp: 0.0,
            pre: [Svf::default(); 2],
            hold: 0.0,
            phase: 1.0,
            c_hold: 0.0,
            c_phase: 1.0,
            wear_line: Line::new((WEAR_MAX_S * sr) as usize + 8),
            wear_lp: [0.0; 2],
            filt: Svf::default(),
            combs: std::array::from_fn(|i| {
                Line::new(((COMBS[i] + spread) as f32 * scale) as usize)
            }),
            comb_lp: [0.0; 4],
            aps: std::array::from_fn(|i| {
                Line::new(((APS[i] + spread / 2) as f32 * scale) as usize)
            }),
        }
    }

    fn reset(&mut self) {
        self.fast = 0.0;
        self.slow = 0.0;
        self.soft_lp = 0.0;
        self.sat_lp = 0.0;
        for p in self.pre.iter_mut() {
            p.clear();
        }
        self.hold = 0.0;
        self.phase = 1.0;
        self.c_hold = 0.0;
        self.c_phase = 1.0;
        self.wear_line.clear();
        self.wear_lp = [0.0; 2];
        self.filt.clear();
        for c in self.combs.iter_mut() {
            c.clear();
        }
        self.comb_lp = [0.0; 4];
        for a in self.aps.iter_mut() {
            a.clear();
        }
    }
}

/// The PULSE drum bus.
pub struct PulseFx {
    sr: f32,
    ch: [Channel; 2],
    rng: Noise,
    // Stage amounts, gliding.
    g_soft: Smooth,
    g_sat: Smooth,
    g_tube: Smooth,
    g_smp: Smooth,
    g_crush: Smooth,
    g_wear: Smooth,
    g_pump: Smooth,
    g_filt: Smooth,
    g_room: Smooth,
    cut: Smooth,
    res: Smooth,
    crush_amt: Smooth,
    // The sampler's settings in use (a change fades out, switches, fades in).
    smp_now: (usize, usize),
    // Wear motion.
    wow_ph: f32,
    flut_ph: f32,
    drop: f32,
    drop_t: f32,
    // Pump.
    env: f32,
    // Filter control rate.
    ctl: u32,
    // The room is ringing (keeps running until silent after a fade out).
    room_live: u32,
}

impl PulseFx {
    pub fn new(sr: f32, seed: u32) -> Self {
        let sr = sr.max(8000.0);
        PulseFx {
            sr,
            ch: [Channel::new(sr, 0), Channel::new(sr, ROOM_SPREAD)],
            rng: Noise::new(seed | 1),
            g_soft: Smooth::new(sr, 30.0),
            g_sat: Smooth::new(sr, 30.0),
            g_tube: Smooth::new(sr, 30.0),
            g_smp: Smooth::new(sr, 15.0),
            g_crush: Smooth::new(sr, 30.0),
            g_wear: Smooth::new(sr, 60.0),
            g_pump: Smooth::new(sr, 30.0),
            g_filt: Smooth::new(sr, 30.0),
            g_room: Smooth::new(sr, 40.0),
            cut: Smooth {
                v: 1.0,
                ..Smooth::new(sr, 25.0)
            },
            res: Smooth::new(sr, 25.0),
            crush_amt: Smooth::new(sr, 30.0),
            smp_now: (0, 0),
            wow_ph: 0.0,
            flut_ph: 0.0,
            drop: 1.0,
            drop_t: 1.0,
            env: 0.0,
            ctl: 0,
            room_live: 0,
        }
    }

    /// How long the bus rings after its input stops (seconds).
    pub fn tail_s(p: &PulseFxParams) -> f32 {
        let mut t = 0.05f32;
        if p.room > 0.0 {
            t = t.max(1.2);
        }
        if p.pump > 0.0 {
            t = t.max(0.4);
        }
        if p.wear > 0.0 {
            t = t.max(WEAR_MAX_S + 0.05);
        }
        t
    }

    pub fn reset(&mut self) {
        for c in self.ch.iter_mut() {
            c.reset();
        }
        self.env = 0.0;
        self.drop = 1.0;
        self.drop_t = 1.0;
        self.room_live = 0;
    }

    /// Process a stereo block in place. `beats` is the song position in
    /// quarter notes at the block's start, `beat_step` quarter notes per
    /// sample (the sweep follows the tempo).
    pub fn process(
        &mut self,
        p: &PulseFxParams,
        beats: f64,
        beat_step: f64,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        let sr = self.sr;
        let on = |x: f32| if x > 1e-4 { 1.0 } else { 0.0 };
        let soften = p.soften.clamp(0.0, 1.0);
        let sat = p.sat.clamp(0.0, 1.0);
        let wear = p.wear.clamp(0.0, 1.0);
        let pump = p.pump.clamp(0.0, 1.0);
        let room = p.room.clamp(0.0, 1.0);
        let cutoff = p.cutoff.clamp(0.0, 1.0);
        let sweep = p.sweep.clamp(0.0, 1.0);
        let filt_on = cutoff < 0.999 || sweep > 1e-4 || p.reso > 1e-4;
        let smp_want = (p.bits.min(2), p.rate.min(3));
        let smp_on = smp_want != (0, 0);
        // Fade the sampler out before its settings change.
        let smp_target = if smp_want == self.smp_now && smp_on {
            1.0
        } else {
            0.0
        };
        if self.g_smp.v == 0.0 && smp_want != self.smp_now {
            self.smp_now = smp_want;
            for c in self.ch.iter_mut() {
                for f in c.pre.iter_mut() {
                    f.clear();
                }
            }
        }
        // Sampler: the dull filter before the converter, then hold and
        // quantise (the aliasing stays, as on the old machines).
        let (bits_i, rate_i) = self.smp_now;
        let s_rate = SAMPLER_RATES[rate_i];
        let s_step = if s_rate > 0.0 {
            (s_rate / sr).min(1.0)
        } else {
            1.0
        };
        let s_levels = if bits_i > 0 {
            2f32.powf(SAMPLER_BITS[bits_i] - 1.0)
        } else {
            0.0
        };
        let pre_hz = if s_rate > 0.0 {
            0.42 * s_rate
        } else {
            0.45 * sr
        };
        for c in self.ch.iter_mut() {
            // A gentle two-stage roll-off (the "dull" of an old sampler).
            c.pre[0].set(sr, pre_hz, 0.6);
            c.pre[1].set(sr, pre_hz * 1.1, 0.55);
        }
        // Pump: attack 3 ms, release from glue (120 ms) to pumping (320 ms).
        let att = 1.0 - (-1.0 / (0.003 * sr)).exp();
        let rel = 1.0 - (-1.0 / ((0.12 + 0.2 * pump) * sr)).exp();
        // Soften: envelopes 1 ms and 40 ms.
        let kf = 1.0 - (-1.0 / (0.001 * sr)).exp();
        let ks = 1.0 - (-1.0 / (0.04 * sr)).exp();
        let soft_lp_k = 1.0 - (-TAU * (9000.0 - 6000.0 * soften) / sr).exp();
        // Wear: dull highs and motion.
        let wear_lp_k = 1.0 - (-TAU * (16000.0 - 11000.0 * wear) / sr).exp();
        let wow_inc = 0.55 / sr;
        let flut_inc = 6.8 / sr;
        let base_d = 0.004 * sr;
        let wear_len = self.ch[0].wear_line.len;
        // Crush.
        let room_fb = 0.78;
        let room_damp = 0.35;
        let tube = p.sat_kind == 1;
        let sweep_beats = p.sweep_beats.max(1.0 / 16.0);
        let res_t = p.reso.clamp(0.0, 1.0);
        let active_any = on(soften)
            + on(sat)
            + on(wear)
            + on(pump)
            + on(room)
            + on(p.crush)
            + if filt_on { 1.0 } else { 0.0 }
            + if smp_on { 1.0 } else { 0.0 };
        let idle = active_any == 0.0
            && self.g_soft.v == 0.0
            && self.g_sat.v == 0.0
            && self.g_smp.v == 0.0
            && self.g_crush.v == 0.0
            && self.g_wear.v == 0.0
            && self.g_pump.v == 0.0
            && self.g_filt.v == 0.0
            && self.g_room.v == 0.0
            && self.room_live == 0;
        if idle {
            return;
        }
        for i in 0..n {
            // Amounts glide; a stage fades in over its first tenth.
            let vs = self.g_soft.next(soften);
            let va = self.g_sat.next(sat);
            let vt = self.g_tube.next(if tube { 1.0 } else { 0.0 });
            let gs = (vs * 10.0).min(1.0);
            let ga = (va * 10.0).min(1.0);
            let gm = self.g_smp.next(smp_target);
            let gc = self.g_crush.next(on(p.crush));
            let vw = self.g_wear.next(wear);
            let vp = self.g_pump.next(pump);
            let gw = (vw * 10.0).min(1.0);
            let gp = (vp * 10.0).min(1.0);
            let gf = self.g_filt.next(if filt_on { 1.0 } else { 0.0 });
            let gr = self.g_room.next(room);
            let ca = self.crush_amt.next(p.crush.clamp(0.0, 1.0));
            let mut x = [l[i], r[i]];
            // Soften: the attack above the body comes down.
            if gs > 0.0 {
                let lvl = 0.5 * (x[0].abs() + x[1].abs());
                let c0 = &mut self.ch[0];
                c0.fast += (lvl - c0.fast) * kf;
                c0.slow += (lvl - c0.slow) * ks;
                let over = (c0.fast / c0.slow.max(1e-6)).max(1.0);
                let g = over.powf(-0.85 * vs);
                for (k, xk) in x.iter_mut().enumerate() {
                    let c = &mut self.ch[k];
                    c.soft_lp += (*xk * g - c.soft_lp) * soft_lp_k;
                    let wet = c.soft_lp;
                    *xk += (wet - *xk) * gs;
                }
            }
            // Saturation.
            if ga > 0.0 {
                for (k, xk) in x.iter_mut().enumerate() {
                    let sat_d = 1.0 + 5.0 * va;
                    let sat_norm = 1.0 / sat_d.tanh();
                    let d = *xk * sat_d;
                    // Tube: even harmonics, asymmetric, the centre kept.
                    let b = 0.25 * va;
                    let tube_y = ((d + b).tanh() - b.tanh()) * sat_norm;
                    // Tape: odd harmonics and a soft top.
                    let c = &mut self.ch[k];
                    c.sat_lp += (d.tanh() * sat_norm - c.sat_lp) * 0.6;
                    let wet = c.sat_lp + (tube_y - c.sat_lp) * vt;
                    *xk += (wet - *xk) * ga;
                }
            }
            // The sampler.
            if gm > 0.0 {
                for (k, xk) in x.iter_mut().enumerate() {
                    let c = &mut self.ch[k];
                    let y0 = c.pre[0].tick(*xk).0;
                    let y = c.pre[1].tick(y0).0;
                    c.phase += s_step;
                    if c.phase >= 1.0 {
                        c.phase -= 1.0;
                        c.hold = if s_levels > 0.0 {
                            (y * s_levels).round() / s_levels
                        } else {
                            y
                        };
                    }
                    *xk += (c.hold - *xk) * gm;
                }
            }
            // Bitcrush and decimate.
            if gc > 0.0 {
                let levels = 2f32.powf(15.0 - 11.0 * ca);
                let step = 1.0 / (1.0 + 23.0 * ca * ca);
                for (k, xk) in x.iter_mut().enumerate() {
                    let c = &mut self.ch[k];
                    c.c_phase += step;
                    if c.c_phase >= 1.0 {
                        c.c_phase -= 1.0;
                        c.c_hold = (*xk * levels).round() / levels;
                    }
                    *xk += (c.c_hold - *xk) * gc;
                }
            }
            // Cassette wear.
            if gw > 0.0 {
                self.wow_ph += wow_inc;
                if self.wow_ph >= 1.0 {
                    self.wow_ph -= 1.0;
                }
                self.flut_ph += flut_inc * (1.0 + 0.1 * self.rng.next());
                if self.flut_ph >= 1.0 {
                    self.flut_ph -= 1.0;
                }
                // Dropouts: now and then the level dips for a moment.
                if self.rng.next() > 1.0 - 2.0 * wear * wear / sr * 1.5 {
                    self.drop_t = 0.35 + 0.4 * (0.5 + 0.5 * self.rng.next());
                }
                self.drop += (self.drop_t - self.drop) * 0.004;
                self.drop_t += (1.0 - self.drop_t) * 0.0004;
                let dep = vw * sr;
                let d = base_d
                    + 0.0025 * dep * (0.5 + 0.5 * (TAU * self.wow_ph).sin())
                    + 0.0003 * dep * (TAU * self.flut_ph).sin();
                for (k, xk) in x.iter_mut().enumerate() {
                    let c = &mut self.ch[k];
                    let line = &mut c.wear_line;
                    line.buf[line.at] = *xk;
                    let pos =
                        line.at as f32 + line.len as f32 - d.clamp(1.0, (wear_len - 3) as f32);
                    let i0 = pos.floor() as usize % line.len;
                    let fr = pos - pos.floor();
                    let a = line.buf[i0];
                    let b = line.buf[(i0 + 1) % line.len];
                    line.at = (line.at + 1) % line.len;
                    let mut y = a + (b - a) * fr;
                    y *= 1.0 - (1.0 - self.drop) * vw;
                    c.wear_lp[0] += (y - c.wear_lp[0]) * wear_lp_k;
                    c.wear_lp[1] += (c.wear_lp[0] - c.wear_lp[1]) * wear_lp_k;
                    *xk += (c.wear_lp[1] - *xk) * gw;
                }
            }
            // The pump.
            if gp > 0.0 {
                let lvl = x[0].abs().max(x[1].abs());
                let k = if lvl > self.env { att } else { rel };
                self.env += (lvl - self.env) * k;
                let thresh = 0.5 * (1.0 - 0.85 * vp);
                let ratio = 2.0 + 8.0 * vp;
                let makeup = 1.0 + 1.5 * vp;
                let g = if self.env > thresh {
                    (thresh / self.env).powf(1.0 - 1.0 / ratio)
                } else {
                    1.0
                } * makeup;
                for xk in x.iter_mut() {
                    let wet = (*xk * g).clamp(-1.5, 1.5);
                    *xk += (wet - *xk) * gp;
                }
            }
            // The filter and its tempo sweep (control rate 16).
            if gf > 0.0 {
                if self.ctl == 0 {
                    self.ctl = 16;
                    let ph = ((beats + i as f64 * beat_step) / sweep_beats).fract() as f32;
                    // Closes and opens once a period.
                    let lfo = 0.5 - 0.5 * (TAU * ph).cos();
                    let c = self.cut.next(cutoff);
                    let q = 0.6 + 7.0 * self.res.next(res_t).powi(2);
                    let oct = 9.0 * c - 5.0 * sweep * lfo;
                    let hz = 40.0 * 2f32.powf(oct.max(0.0));
                    for ch in self.ch.iter_mut() {
                        ch.filt.set(sr, hz.min(0.45 * sr), q);
                    }
                }
                self.ctl -= 1;
                for (k, xk) in x.iter_mut().enumerate() {
                    let y = self.ch[k].filt.tick(*xk).0;
                    *xk += (y - *xk) * gf;
                }
            }
            // The short room.
            if gr > 0.0 || self.room_live > 0 {
                let mut tail = 0.0f32;
                for (k, xk) in x.iter_mut().enumerate() {
                    let c = &mut self.ch[k];
                    // The amount feeds the room (turned down, it rings out).
                    let inp = *xk * 0.18 * gr;
                    let mut acc = 0.0;
                    for j in 0..4 {
                        let line = &mut c.combs[j];
                        let y = line.buf[line.at];
                        c.comb_lp[j] += (y - c.comb_lp[j]) * (1.0 - room_damp);
                        line.buf[line.at] = inp + c.comb_lp[j] * room_fb;
                        line.at = (line.at + 1) % line.len;
                        acc += y;
                    }
                    for line in c.aps.iter_mut() {
                        let b = line.buf[line.at];
                        let y = -acc + b;
                        line.buf[line.at] = acc + b * 0.5;
                        line.at = (line.at + 1) % line.len;
                        acc = y;
                    }
                    tail = tail.max(acc.abs());
                    *xk += acc * 0.9;
                }
                if gr > 1e-5 || tail > 1e-5 {
                    self.room_live = (0.2 * sr) as u32;
                } else {
                    self.room_live = self.room_live.saturating_sub(1);
                }
            }
            l[i] = x[0];
            r[i] = x[1];
        }
        let _ = PI;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    fn drums(n: usize) -> (Vec<f32>, Vec<f32>) {
        // A decaying hit every quarter at 120 BPM plus a quiet tone.
        let l: Vec<f32> = (0..n)
            .map(|i| {
                let t = (i % 24000) as f32 / SR;
                0.6 * (-t * 18.0).exp() * (TAU * 70.0 * t).sin()
                    + 0.3 * (-t * 60.0).exp() * (TAU * 2300.0 * t).sin()
            })
            .collect();
        (l.clone(), l)
    }

    fn run(p: &PulseFxParams, n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut fx = PulseFx::new(SR, 3);
        let (mut l, mut r) = drums(n);
        let dp = 2.0 / SR as f64;
        let mut pos = 0;
        while pos < n {
            let e = (pos + 256).min(n);
            fx.process(p, pos as f64 * dp, dp, &mut l[pos..e], &mut r[pos..e]);
            pos = e;
        }
        (l, r)
    }

    fn diff(a: &[f32], b: &[f32]) -> f32 {
        (a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>() / a.len() as f32).sqrt()
    }

    fn max_jump(x: &[f32]) -> f32 {
        x.windows(2).fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()))
    }

    #[test]
    fn all_off_is_unity() {
        let (dl, _) = drums(48000);
        let (l, r) = run(
            &PulseFxParams {
                cutoff: 1.0,
                ..Default::default()
            },
            48000,
        );
        assert_eq!(l, dl);
        assert_eq!(r, dl);
    }

    #[test]
    fn every_stage_changes_the_sound_and_stays_finite() {
        let base = PulseFxParams {
            cutoff: 1.0,
            sweep_beats: 4.0,
            ..Default::default()
        };
        let (dl, _) = drums(96000);
        let cases: [(&str, PulseFxParams); 12] = [
            ("tape", PulseFxParams { sat: 0.8, ..base }),
            (
                "tube",
                PulseFxParams {
                    sat: 0.8,
                    sat_kind: 1,
                    ..base
                },
            ),
            ("12 bit", PulseFxParams { bits: 1, ..base }),
            ("8 bit", PulseFxParams { bits: 2, ..base }),
            ("26k", PulseFxParams { rate: 1, ..base }),
            (
                "11k 8 bit",
                PulseFxParams {
                    rate: 3,
                    bits: 2,
                    ..base
                },
            ),
            ("wear", PulseFxParams { wear: 1.0, ..base }),
            ("pump", PulseFxParams { pump: 1.0, ..base }),
            ("crush", PulseFxParams { crush: 0.8, ..base }),
            (
                "filter",
                PulseFxParams {
                    cutoff: 0.4,
                    reso: 0.6,
                    ..base
                },
            ),
            ("sweep", PulseFxParams { sweep: 0.8, ..base }),
            ("room", PulseFxParams { room: 0.8, ..base }),
        ];
        for (name, p) in cases {
            let (l, r) = run(&p, 96000);
            assert!(l.iter().chain(&r).all(|s| s.is_finite()), "{name}");
            let peak = l.iter().fold(0.0f32, |a, s| a.max(s.abs()));
            assert!(peak < 1.6, "{name}: {peak}");
            let d = diff(&l[48000..], &dl[48000..]);
            eprintln!("{name:10} differs by {d:.4}, peak {peak:.2}");
            assert!(d > 0.002, "{name} does nothing ({d})");
        }
        let (l, _) = run(
            &PulseFxParams {
                soften: 1.0,
                ..base
            },
            96000,
        );
        let pk = |x: &[f32]| x.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        assert!(
            pk(&l[48000..]) < pk(&dl[48000..]) * 0.9,
            "soften keeps the attack"
        );
    }

    #[test]
    fn switching_stages_does_not_click() {
        // A steady tone: every stage turned on and off and changed.
        let n = 4096;
        let mut fx = PulseFx::new(SR, 3);
        let mut worst = 0.0f32;
        let mut ph = 0.0f32;
        let mut prev = 0.0f32;
        let mut first = true;
        let steps = [
            PulseFxParams {
                cutoff: 1.0,
                ..Default::default()
            },
            PulseFxParams {
                cutoff: 1.0,
                bits: 2,
                rate: 3,
                ..Default::default()
            },
            PulseFxParams {
                cutoff: 1.0,
                bits: 1,
                rate: 1,
                ..Default::default()
            },
            PulseFxParams {
                cutoff: 0.5,
                reso: 0.5,
                ..Default::default()
            },
            PulseFxParams {
                cutoff: 1.0,
                crush: 0.7,
                ..Default::default()
            },
            PulseFxParams {
                cutoff: 1.0,
                wear: 1.0,
                ..Default::default()
            },
            PulseFxParams {
                cutoff: 1.0,
                sat: 1.0,
                sat_kind: 1,
                ..Default::default()
            },
            PulseFxParams {
                cutoff: 1.0,
                room: 1.0,
                ..Default::default()
            },
            PulseFxParams {
                cutoff: 1.0,
                ..Default::default()
            },
        ];
        for p in steps.iter().cycle().take(30) {
            let mut l: Vec<f32> = (0..n)
                .map(|_| {
                    ph += 110.0 / SR;
                    0.3 * (TAU * ph).sin()
                })
                .collect();
            let mut r = l.clone();
            fx.process(p, 0.0, 2.0 / SR as f64, &mut l, &mut r);
            let mut w = max_jump(&l);
            if !first {
                w = w.max((l[0] - prev).abs());
            }
            first = false;
            worst = worst.max(w);
            prev = l[n - 1];
        }
        // The tone's own step is 0.3 * 2 pi * 110 / 48000 (about 0.004);
        // the crush holds make steps of their own (up to the hold).
        eprintln!("steepest step {worst:.4}");
        assert!(worst < 0.06, "{worst}");
    }

    #[test]
    fn the_room_rings_out_after_it_is_turned_off() {
        let mut fx = PulseFx::new(SR, 3);
        let p = PulseFxParams {
            cutoff: 1.0,
            room: 1.0,
            ..Default::default()
        };
        let mut l = vec![0.0f32; 4800];
        let mut r = vec![0.0f32; 4800];
        l[0] = 1.0;
        r[0] = 1.0;
        fx.process(&p, 0.0, 0.0, &mut l, &mut r);
        let off = PulseFxParams {
            cutoff: 1.0,
            ..Default::default()
        };
        let mut tail = 0.0f32;
        for _ in 0..100 {
            let mut a = vec![0.0f32; 4800];
            let mut b = vec![0.0f32; 4800];
            fx.process(&off, 0.0, 0.0, &mut a, &mut b);
            tail = a.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        }
        assert!(tail < 1e-5, "{tail}");
    }
}

//! The stages after the instruments: soundboard body and sympathetic
//! strings (pianos), tone tilt, tube drive, the rotary speaker, tremolo
//! and autopan, tape (age, wow and flutter, hiss), width and output.
//! Every control is smoothed per sample, so nothing clicks.
use crate::dsp::*;
use crate::params::*;
use niruaudio::dsp::{Biquad, Shape};
use niruaudio::plugin::Transport;

/// Pitch classes of the sympathetic strings (an open low octave).
const SYMP: usize = 12;

pub struct Fx {
    sr: f32,
    // Body: three peaks per side.
    body: [[Biquad; 3]; 2],
    body_key: (usize, i32),
    // Sympathetic strings.
    combs: Vec<Delay>,
    comb_len: [usize; SYMP],
    comb_lp: [f32; SYMP],
    comb_g: [f32; SYMP],
    comb_in: [f32; SYMP],
    res: Smooth,
    // Tone tilt.
    tilt_lp: [Lp1; 2],
    lo: Smooth,
    hi: Smooth,
    // Drive.
    drive: Smooth,
    drive_lp: [Lp1; 2],
    dc: [DcBlock; 2],
    // Rotary.
    xo_lo: [Biquad; 2],
    xo_hi: [Biquad; 2],
    horn_line: Delay,
    drum_line: Delay,
    horn_lp: Lp1,
    pub horn_angle: f32,
    pub drum_angle: f32,
    pub horn_rate: f32,
    pub drum_rate: f32,
    rot_mix: Smooth,
    spread: Smooth,
    // Tremolo.
    trem_phase: f64,
    trem_amt: Smooth,
    pan_amt: Smooth,
    // Tape.
    wow_line: [Delay; 2],
    wow_phase: [f32; 3],
    wow_amt: Smooth,
    age: Smooth,
    age_lp: [Lp1; 2],
    age_lp2: [Lp1; 2],
    hiss_rng: Rng,
    hiss_lp: [Lp1; 2],
    hiss_env: Smooth,
    /// All sound off: the sympathetic strings fade out, then are cleared.
    mute: u32,
    primed: bool,
    mute_len: u32,
    width: Smooth,
    out: Smooth,
}

impl Fx {
    pub fn new(sr: f32) -> Self {
        let combs = (0..SYMP)
            .map(|_| Delay::new((sr / 60.0) as usize + 8))
            .collect();
        let mut comb_len = [0usize; SYMP];
        for (i, c) in comb_len.iter_mut().enumerate() {
            // C2 .. B2.
            let hz = key_hz(36.0 + i as f32, 440.0);
            *c = (sr / hz).round() as usize;
        }
        let mut f = Fx {
            sr,
            body: Default::default(),
            body_key: (usize::MAX, -1),
            combs,
            comb_len,
            comb_lp: [0.0; SYMP],
            comb_g: [0.0; SYMP],
            comb_in: [0.0; SYMP],
            res: Smooth::new(0.0, sr, 60.0),
            tilt_lp: [Lp1::default(); 2],
            lo: Smooth::new(1.0, sr, 20.0),
            hi: Smooth::new(1.0, sr, 20.0),
            drive: Smooth::new(0.0, sr, 20.0),
            drive_lp: [Lp1::default(); 2],
            dc: [DcBlock::new(sr, 8.0); 2],
            xo_lo: Default::default(),
            xo_hi: Default::default(),
            horn_line: Delay::new((sr * 0.004) as usize + 8),
            drum_line: Delay::new((sr * 0.004) as usize + 8),
            horn_lp: Lp1::default(),
            horn_angle: 0.0,
            drum_angle: 1.3,
            horn_rate: 0.8,
            drum_rate: 0.66,
            rot_mix: Smooth::new(0.0, sr, 30.0),
            spread: Smooth::new(0.7, sr, 30.0),
            trem_phase: 0.0,
            trem_amt: Smooth::new(0.0, sr, 25.0),
            pan_amt: Smooth::new(0.0, sr, 25.0),
            wow_line: [
                Delay::new((sr * 0.01) as usize + 8),
                Delay::new((sr * 0.01) as usize + 8),
            ],
            wow_phase: [0.0, 0.3, 0.6],
            wow_amt: Smooth::new(0.0, sr, 80.0),
            age: Smooth::new(0.0, sr, 40.0),
            age_lp: [Lp1::default(); 2],
            age_lp2: [Lp1::default(); 2],
            hiss_rng: Rng::new(4242),
            hiss_lp: [Lp1::default(); 2],
            hiss_env: Smooth::new(0.0, sr, 200.0),
            mute: 0,
            primed: false,
            mute_len: (sr * 0.08) as u32,
            width: Smooth::new(0.7, sr, 20.0),
            out: Smooth::new(1.0, sr, 20.0),
        };
        for b in f.xo_lo.iter_mut() {
            b.design(Shape::LowPass, sr, 800.0, 0.707, 0.0);
        }
        for b in f.xo_hi.iter_mut() {
            b.design(Shape::HighPass, sr, 800.0, 0.707, 0.0);
        }
        f.horn_lp.set(sr, 6000.0);
        // Loop gain per pass for a 2.6 s ring, and the input scaled so a
        // comb's energy gain is about one.
        for k in 0..SYMP {
            let g = t60_gain(sr, 2.6).powi(f.comb_len[k] as i32);
            f.comb_g[k] = g;
            f.comb_in[k] = (1.0 - g * g).sqrt();
        }
        for h in f.hiss_lp.iter_mut() {
            h.set(sr, 7000.0);
        }
        f
    }

    /// Back to silence without allocating (hosts may call this on the
    /// audio thread).
    pub fn reset(&mut self) {
        let sr = self.sr;
        for side in self.body.iter_mut() {
            for b in side.iter_mut() {
                b.reset();
            }
        }
        for c in self.combs.iter_mut() {
            c.clear();
        }
        self.comb_lp = [0.0; SYMP];
        for b in self.xo_lo.iter_mut().chain(self.xo_hi.iter_mut()) {
            b.reset();
        }
        self.horn_line.clear();
        self.drum_line.clear();
        for w in self.wow_line.iter_mut() {
            w.clear();
        }
        for f in self
            .tilt_lp
            .iter_mut()
            .chain(self.drive_lp.iter_mut())
            .chain(self.age_lp.iter_mut())
            .chain(self.age_lp2.iter_mut())
            .chain(self.hiss_lp.iter_mut())
        {
            f.z = 0.0;
        }
        self.horn_lp.z = 0.0;
        self.dc = [DcBlock::new(sr, 8.0); 2];
        self.hiss_env.v = 0.0;
        self.mute = 0;
        self.primed = false;
    }

    /// All sound off: silence the ringing parts within 80 ms (the voices
    /// fade in 50).
    pub fn all_off(&mut self) {
        self.mute = self.mute_len;
    }

    /// Control-rate work (every 32 samples).
    /// `sampled`: the sampled grand plays its samples (not the modelled
    /// grand it falls back to).
    pub fn control(&mut self, v: &[f32], t: &Transport, n: usize, mod_wheel: f32, sampled: bool) {
        let sync = (v[TREM_SYNC] as usize).min(SYNC_BEATS.len() - 1);
        // Synced tremolo follows the song: the phase is pulled gently
        // toward the song position, never jumped.
        if sync > 0 && t.playing {
            if let Some(b) = t.beats {
                let want = (b / SYNC_BEATS[sync]).fract();
                let mut err = want - self.trem_phase;
                if err > 0.5 {
                    err -= 1.0;
                }
                if err < -0.5 {
                    err += 1.0;
                }
                self.trem_phase = (self.trem_phase + err * 0.02).rem_euclid(1.0);
            }
        }

        let inst = v[INSTRUMENT] as usize;
        let body = (v[BODY] * 0.2).round() as i32;
        // 0 grand (and the sampled grand's fallback), 1 upright, 2 the
        // sampled grand playing samples.
        let kind = match inst {
            UPRIGHT => 1,
            SAMPLED if sampled => 2,
            _ => 0,
        };
        let key = (kind, body);
        if key != self.body_key {
            self.body_key = key;
            // The recording has its soundboard: Body is neutral at 50 %
            // for the sampled grand (less to the left, more right).
            let b = if kind == 2 {
                (body - 10) as f32 / 20.0
            } else {
                body as f32 / 20.0
            };
            let peaks: [(f32, f32, f32); 3] = if inst == UPRIGHT {
                [(110.0, 1.0, 2.0), (420.0, 1.2, 4.5), (1500.0, 1.4, 2.5)]
            } else {
                [(90.0, 0.9, 3.5), (240.0, 1.1, 2.5), (2600.0, 1.0, -2.0)]
            };
            for side in self.body.iter_mut() {
                for (k, bq) in side.iter_mut().enumerate() {
                    let (hz, q, g) = peaks[k];
                    bq.design(Shape::Peak, self.sr, hz, q, g * b);
                }
            }
        }
        // Rotor speeds: the horn is light and fast to change, the drum
        // heavy and slow (about 1 s and 4 s).
        let mut mode = v[ROTARY] as usize;
        if mode == ROT_SLOW && mod_wheel > 0.5 {
            mode = ROT_FAST;
        }
        let (ht, dt) = match mode {
            ROT_FAST => (6.75, 5.9),
            ROT_SLOW | ROT_OFF => (0.83, 0.67),
            _ => (0.0, 0.0),
        };
        let secs = n as f32 / self.sr;
        let hk = 1.0 - (-secs / if ht > self.horn_rate { 0.55 } else { 0.9 }).exp();
        let dk = 1.0 - (-secs / if dt > self.drum_rate { 3.2 } else { 4.5 }).exp();
        self.horn_rate += (ht - self.horn_rate) * hk;
        self.drum_rate += (dt - self.drum_rate) * dk;
    }

    /// Process the summed instrument (`l`, `r`, plus the piano bus `pl`,
    /// `pr` that gets body and resonance first). `pedal` is the sustain
    /// pedal, `active` whether notes sound (gates the hiss).
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        v: &[f32],
        t: &Transport,
        pedal: f32,
        active: bool,
        pl: &[f32],
        pr: &[f32],
        l: &mut [f32],
        r: &mut [f32],
        n: usize,
    ) {
        let sr = self.sr;
        let tone = v[TONE] * 0.01;
        let lo_t = 10f32.powf(-tone * 6.0 / 20.0);
        let hi_t = 10f32.powf(tone * 8.0 / 20.0);
        let tilt_a = Lp1::coef(sr, 900.0);
        self.tilt_lp[0].a = tilt_a;
        self.tilt_lp[1].a = tilt_a;
        let drive_t = v[DRIVE] * 0.01;
        let res_t = v[RESONANCE] * 0.01 * (0.06 + 0.3 * pedal);
        let rot_t = if v[ROTARY] as usize == ROT_OFF {
            0.0
        } else {
            1.0
        };
        let spread_t = v[SPREAD] * 0.01;
        let mode = v[TREM_MODE] as usize;
        let depth = v[TREM_DEPTH] * 0.01;
        let (tr_t, pan_t) = match mode {
            1 => (depth, 0.0),
            2 => (0.0, depth),
            _ => (0.0, 0.0),
        };
        let sync = (v[TREM_SYNC] as usize).min(SYNC_BEATS.len() - 1);
        let rate = if sync == 0 {
            v[TREM_RATE] as f64
        } else {
            t.bpm() / 60.0 / SYNC_BEATS[sync]
        };
        let trem_inc = rate / sr as f64;
        let wow_t = v[TAPE_WOW] * 0.01;
        let age_t = v[TAPE_AGE] * 0.01;
        let width_t = v[WIDTH] * 0.01;
        let out_t = 10f32.powf(v[OUTPUT] / 20.0);
        if !self.primed {
            // The first block starts at the settings, not from a ramp.
            self.primed = true;
            self.lo.v = lo_t;
            self.hi.v = hi_t;
            self.drive.v = drive_t;
            self.res.v = res_t;
            self.rot_mix.v = rot_t;
            self.spread.v = spread_t;
            self.trem_amt.v = tr_t;
            self.pan_amt.v = pan_t;
            self.wow_amt.v = wow_t;
            self.age.v = age_t;
            self.width.v = width_t;
            self.out.v = out_t;
        }
        let hiss_gate = if active { 1.0 } else { 0.0 };
        let hinc = self.horn_rate * TAU / sr;
        let dinc = self.drum_rate * TAU / sr;
        let horn_d = 0.52e-3 * sr;
        let drum_d = 0.15e-3 * sr;
        for i in 0..n {
            // Pianos: body and sympathetic strings.
            let mut a = pl[i];
            let mut b = pr[i];
            let res = self.res.next(res_t);
            if a != 0.0 || b != 0.0 || res > 1e-6 {
                for k in 0..3 {
                    a = self.body[0][k].tick(a);
                    b = self.body[1][k].tick(b);
                }
                let x = if self.mute > 0 { 0.0 } else { (a + b) * 0.5 };
                let mut sl = 0.0;
                let mut sr2 = 0.0;
                for k in 0..SYMP {
                    let d = self.combs[k].tap(self.comb_len[k] - 1);
                    self.comb_lp[k] += (d - self.comb_lp[k]) * 0.45;
                    let y = x * self.comb_in[k] + self.comb_g[k] * self.comb_lp[k];
                    self.combs[k].push(y);
                    if k % 2 == 0 {
                        sl += d;
                    } else {
                        sr2 += d;
                    }
                }
                let mut mg = 1.0;
                if self.mute > 0 {
                    self.mute -= 1;
                    mg = self.mute as f32 / self.mute_len as f32;
                    if self.mute == 0 {
                        for c in self.combs.iter_mut() {
                            c.clear();
                        }
                        self.comb_lp = [0.0; SYMP];
                    }
                }
                a += sl * res * 1.5 * mg;
                b += sr2 * res * 1.5 * mg;
            }
            let mut x = [l[i] + a, r[i] + b];
            // Tone tilt.
            let lo = self.lo.next(lo_t);
            let hi = self.hi.next(hi_t);
            for c in 0..2 {
                let lp = self.tilt_lp[c].tick(x[c]);
                x[c] = lp * lo + (x[c] - lp) * hi;
            }
            // Tube drive.
            let d = self.drive.next(drive_t);
            if d > 1e-4 {
                let g = 1.0 + 14.0 * d * d + 2.0 * d;
                let blend = (d * 10.0).min(1.0);
                let tone_a = Lp1::coef(sr, 14000.0 - 8000.0 * d);
                for c in 0..2 {
                    let s = (soft(g * x[c] + 0.15 * d) - soft(0.15 * d)) / g.sqrt();
                    self.drive_lp[c].a = tone_a;
                    let s = self.drive_lp[c].tick(s);
                    x[c] = x[c] + (s - x[c]) * blend;
                }
            }
            // Rotary speaker.
            self.horn_angle = (self.horn_angle + hinc) % TAU;
            self.drum_angle = (self.drum_angle + dinc) % TAU;
            let rm = self.rot_mix.next(rot_t);
            if rm > 1e-5 {
                let m = (x[0] + x[1]) * 0.5;
                let lo0 = self.xo_lo[0].tick(m);
                let lo = self.xo_lo[1].tick(lo0);
                let hi0 = self.xo_hi[0].tick(m);
                let hi = self.xo_hi[1].tick(hi0);
                self.horn_line.push(self.horn_lp.tick(hi));
                self.drum_line.push(lo);
                let sp = self.spread.next(spread_t) * std::f32::consts::FRAC_PI_2;
                let mut o = [0.0f32; 2];
                for (c, oc) in o.iter_mut().enumerate() {
                    let side = if c == 0 { -sp } else { sp };
                    let ha = self.horn_angle + side;
                    let da = self.drum_angle + side;
                    let (hs, hc) = ha.sin_cos();
                    let (ds, dc) = da.sin_cos();
                    let h = self.horn_line.read(horn_d * (1.0 + hs)) * (0.62 + 0.38 * hc);
                    let dr = self.drum_line.read(drum_d * (1.0 + ds)) * (0.8 + 0.2 * dc);
                    *oc = (h + dr) * 1.25;
                }
                x[0] += (o[0] - x[0]) * rm;
                x[1] += (o[1] - x[1]) * rm;
            }
            // Tremolo and autopan.
            self.trem_phase += trem_inc;
            if self.trem_phase >= 1.0 {
                self.trem_phase -= 1.0;
            }
            let ta = self.trem_amt.next(tr_t);
            let pa = self.pan_amt.next(pan_t);
            if ta > 1e-5 || pa > 1e-5 {
                let s = (self.trem_phase as f32 * TAU).sin();
                let tg = 1.0 - ta * (0.5 + 0.5 * s);
                let gl = tg * (1.0 - pa * (0.5 + 0.5 * s));
                let gr = tg * (1.0 - pa * (0.5 - 0.5 * s));
                x[0] *= gl;
                x[1] *= gr;
            }
            // Tape: wow and flutter, worn highs, saturation, hiss.
            let w = self.wow_amt.next(wow_t);
            let ag = self.age.next(age_t);
            let mut rates = [0.55f32, 0.83, 7.1];
            for (k, ph) in self.wow_phase.iter_mut().enumerate() {
                *ph += rates[k] / sr;
                if *ph >= 1.0 {
                    *ph -= 1.0;
                }
                rates[k] = (*ph * TAU).sin();
            }
            for c in 0..2 {
                self.wow_line[c].push(x[c]);
            }
            if w > 1e-5 {
                let mod_ = 0.6 * (1.0 + rates[0]) + 0.4 * (1.0 + rates[1]);
                let dly = w * (1.5e-3 * sr * mod_ + 0.07e-3 * sr * (1.0 + rates[2]));
                for c in 0..2 {
                    x[c] = self.wow_line[c].read(dly);
                }
            }
            if ag > 1e-4 {
                let a1 = Lp1::coef(sr, 19000.0 * 0.12f32.powf(ag));
                let hiss_amp =
                    10f32.powf((-84.0 + 34.0 * ag) / 20.0) * self.hiss_env.next(hiss_gate);
                for c in 0..2 {
                    self.age_lp[c].a = a1;
                    self.age_lp2[c].a = a1;
                    let y = self.age_lp2[c].tick(self.age_lp[c].tick(x[c]));
                    let sat = soft(y * (1.0 + 1.5 * ag)) / (1.0 + 1.5 * ag);
                    let nz = self.hiss_lp[c].tick(self.hiss_rng.bi()) * hiss_amp;
                    let y = sat + nz;
                    x[c] += (y - x[c]) * (ag * 20.0).min(1.0);
                }
            }
            // DC (drive and pickups), width and output.
            let a0 = self.dc[0].tick(x[0]);
            let a1 = self.dc[1].tick(x[1]);
            let wd = self.width.next(width_t);
            let mid = (a0 + a1) * 0.5;
            let side = (a0 - a1) * 0.5 * wd;
            let g = self.out.next(out_t);
            l[i] = (mid + side) * g;
            r[i] = (mid - side) * g;
        }
    }
}

//! One voice: sixteen modes of an object, rung by a touch (strike), a bow,
//! a scrape or breath, at the played pitch. Each mode is a complex
//! one-pole (a phasor that rotates at the mode's frequency and shrinks at
//! its decay), so frequencies and lengths move without clicks. Three
//! inputs reach the modes, each scaled so a mode's level does not depend
//! on its length: a touch (an impulse, full level at once), noise (scaled
//! by sqrt(1 - r^2)) and a coherent drive (a bow's pulse train or a
//! sympathetic pull, scaled by 1 - r).
// Mode arrays are walked by index in lock step.
#![allow(clippy::needless_range_loop)]
use crate::dsp::{sin_turns, unit, Lp1, Noise};
use crate::objects::{formant_gain, Object, M};
use crate::params::{EX_BOW, EX_SCRAPE, EX_STRIKE};
use std::f32::consts::TAU;

/// Samples per control step (coefficients, envelopes, drift).
pub const CTRL: usize = 32;

/// What a part tells its voices every control step.
#[derive(Clone, Copy, Debug)]
pub struct PartSet {
    pub obj: Object,
    /// Base length of the modes in seconds.
    pub decay_s: f32,
    /// Extra damping of the highs (DARKER).
    pub tilt_extra: f32,
    /// Scales how bright a touch is (0..1).
    pub bright: f32,
    pub excite: usize,
    /// Continuous pressure 0..1.5 (the part's pressure, the wheel and
    /// aftertouch).
    pub pressure: f32,
    pub attack_s: f32,
    pub release_s: f32,
    /// Slow life (0..1).
    pub evolve: f32,
    /// How many modes play (8..16).
    pub modes: usize,
    /// Ice cracks and rust rattle (object, scaled).
    pub width: f32,
    /// Phantom level and depth (VEIL only; 0 none).
    pub phantom: f32,
    pub phantom_depth: usize,
    /// Glide time in seconds (0: none).
    pub glide_s: f32,
}

impl Default for PartSet {
    fn default() -> Self {
        PartSet {
            obj: crate::objects::OBJECTS[0],
            decay_s: 5.0,
            tilt_extra: 0.0,
            bright: 0.5,
            excite: EX_STRIKE,
            pressure: 0.0,
            attack_s: 0.01,
            release_s: 1.0,
            evolve: 0.0,
            modes: M,
            width: 1.0,
            phantom: 0.0,
            phantom_depth: 0,
            glide_s: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Voice {
    pub active: bool,
    pub gate: bool,
    /// A sympathetic voice: no excitation of its own, always listening.
    pub sym: bool,
    pub key: u8,
    pub vel: f32,
    /// The note (MIDI number with octave and detune) and where it glides.
    pub note: f32,
    pub target: f32,
    /// Extra pitch in semitones (bend, ghost drift).
    pub bend: f32,
    pub f0: f32,
    /// Start order (for stealing).
    pub age: u64,
    // The modes.
    zr: [f32; M],
    zi: [f32; M],
    c: [f32; M],
    s: [f32; M],
    r: [f32; M],
    g: [f32; M],
    gn: [f32; M],
    gc: [f32; M],
    pl: [f32; M],
    pr: [f32; M],
    norm: f32,
    // Excitation.
    env: f32,
    burst_pos: u32,
    burst_len: u32,
    burst_amp: f32,
    phase: f32,
    grain: f32,
    pink: [f32; 3],
    lp: Lp1,
    hp: Lp1,
    noise: Noise,
    /// Release blend (0 held, 1 releasing).
    rel: f32,
    /// Fading out before a stolen voice restarts.
    fade: f32,
    fading: bool,
    pending: Option<(u8, f32, f32)>,
    // Life.
    wob: [f32; 2],
    seed: u32,
    rnd: u64,
    restrike_in: f32,
    pub sym_imp: f32,
    pub sym_cont: f32,
    /// Rendered now: set by every touch at once, re-decided only at the
    /// control steps (so the same notes give the same samples at any
    /// block size).
    live: bool,
    // Phantom (four sines over the voice's own level).
    follow: f32,
    ph: [f32; 4],
    /// The level the screen shows.
    pub level: f32,
    energy: f32,
    /// The output's power since the last control step, and the gain last
    /// used (the level and the energy are kept at control rate, so a
    /// voice does the same at any block size).
    e_sum: f32,
    e_n: u32,
    g_last: f32,
    tick: u32,
}

impl Voice {
    pub fn new(seed: u32) -> Self {
        Voice {
            active: false,
            gate: false,
            sym: false,
            key: 0,
            vel: 0.0,
            note: 60.0,
            target: 60.0,
            bend: 0.0,
            f0: 261.6,
            age: 0,
            zr: [0.0; M],
            zi: [0.0; M],
            c: [0.0; M],
            s: [0.0; M],
            r: [0.0; M],
            g: [0.0; M],
            gn: [0.0; M],
            gc: [0.0; M],
            pl: [0.0; M],
            pr: [0.0; M],
            norm: 0.0,
            env: 0.0,
            burst_pos: 0,
            burst_len: 0,
            burst_amp: 0.0,
            phase: 0.0,
            grain: 0.0,
            pink: [0.0; 3],
            lp: Lp1::default(),
            hp: Lp1::default(),
            noise: Noise::new(seed.wrapping_mul(2654435761).max(1)),
            rel: 0.0,
            fade: 1.0,
            fading: false,
            pending: None,
            wob: [0.0, 0.37],
            seed,
            rnd: 0,
            restrike_in: 8.0,
            sym_imp: 0.0,
            sym_cont: 0.0,
            live: false,
            follow: 0.0,
            ph: [0.0; 4],
            level: 0.0,
            energy: 0.0,
            e_sum: 0.0,
            e_n: 0,
            g_last: 0.0,
            tick: 0,
        }
    }

    pub fn reset(&mut self) {
        let (seed, sym) = (self.seed, self.sym);
        *self = Voice::new(seed);
        self.sym = sym;
    }

    fn rand(&mut self) -> f32 {
        self.rnd += 1;
        unit(self.seed, self.rnd)
    }

    /// Start a note (or, on a sounding voice, fade it first).
    pub fn start(&mut self, key: u8, note: f32, vel: f32, from: Option<f32>, age: u64) {
        self.age = age;
        self.live = true;
        if self.active && self.energy > 1e-6 && self.key != key {
            // The voice belongs to the new key at once: its note-off (or
            // all notes off) finds it and cancels the waiting note.
            self.pending = Some((key, note, vel));
            self.key = key;
            self.gate = true;
            self.fading = true;
            if let Some(f) = from {
                self.note = f;
            }
            return;
        }
        self.begin(key, note, vel, from);
    }

    fn begin(&mut self, key: u8, note: f32, vel: f32, from: Option<f32>) {
        let was = self.active;
        self.active = true;
        self.gate = true;
        self.key = key;
        self.vel = vel;
        self.target = note;
        self.note = from.unwrap_or(note);
        self.rel = 0.0;
        self.fade = 1.0;
        self.fading = false;
        self.env = if was { self.env } else { 0.0 };
        self.tick = 0;
        self.restrike_in = 3.0 + 9.0 * self.rand();
    }

    /// A touch on the object: a short burst (harder is shorter, brighter).
    pub fn strike(&mut self, sr: f32, amount: f32, hardness: f32) {
        self.live = true;
        let len = (sr * (0.0008 + 0.007 * (1.0 - hardness.clamp(0.0, 1.0)))) as u32;
        self.burst_len = len.max(2);
        self.burst_pos = 0;
        // The burst's area is `amount`: the modes ring at their level.
        self.burst_amp = amount * std::f32::consts::PI / (2.0 * self.burst_len as f32);
    }

    /// A glide to a new note without a new touch (legato).
    pub fn glide_to(&mut self, key: u8, note: f32, vel: f32) {
        self.live = true;
        self.key = key;
        self.target = note;
        self.vel = self.vel.max(vel * 0.8);
        self.gate = true;
        self.rel = 0.0;
    }

    pub fn release(&mut self) {
        self.gate = false;
        // A note still waiting for the old one to fade never starts.
        self.pending = None;
    }

    /// Stop at once (a short fade).
    pub fn kill(&mut self) {
        self.live = true;
        self.gate = false;
        self.fading = true;
        self.pending = None;
    }

    /// The control step: pitch, envelope coefficients, mode coefficients.
    pub fn control(&mut self, sr: f32, ps: &PartSet, cents_off: f32) {
        let dt = CTRL as f32 / sr;
        // Energy of the modes (for the end of the voice) and the meter.
        let mut e = 0.0f32;
        for k in 0..M {
            e += self.zr[k] * self.zr[k] + self.zi[k] * self.zi[k];
        }
        self.energy = e * self.g_last * self.g_last + self.env * p_floor(ps.pressure.max(0.0));
        self.sym_cont *= 0.98;
        if self.e_n > 0 {
            let rms = (self.e_sum / self.e_n as f32).sqrt();
            self.level += (rms - self.level) * 0.2;
            self.e_sum = 0.0;
            self.e_n = 0;
        }
        if self.fading {
            self.fade -= dt / 0.006;
            if self.fade <= 0.0 {
                self.fade = 0.0;
                self.zr = [0.0; M];
                self.zi = [0.0; M];
                self.fading = false;
                match self.pending.take() {
                    Some((k, n, v)) => {
                        self.active = false;
                        self.begin(k, n, v, Some(self.note));
                        self.strike_for(sr, ps);
                    }
                    None if self.sym => {
                        // A sympathetic voice is silenced, not ended.
                        self.fade = 1.0;
                    }
                    None => {
                        self.active = false;
                        return;
                    }
                }
            }
        }
        // Glide.
        if ps.glide_s > 0.0 {
            let a = (dt / (ps.glide_s * 0.35)).min(1.0);
            self.note += (self.target - self.note) * a;
        } else {
            self.note = self.target;
        }
        let f0 = crate::dsp::midi_hz(self.note + self.bend + cents_off / 100.0);
        self.f0 = f0;
        // Release blend.
        let want_rel = if self.gate || self.sym { 0.0 } else { 1.0 };
        self.rel += (want_rel - self.rel) * (dt / 0.05).min(1.0);
        // Drift of the modes.
        let o = &ps.obj;
        self.wob[0] = (self.wob[0] + o.wobble_hz * dt).fract();
        self.wob[1] = (self.wob[1] + o.wobble_hz * 1.37 * dt).fract();
        let wob_c = o.wobble * (0.4 + 0.6 * ps.evolve);
        // Lengths every fourth step (and on the first), rotation every step.
        let full = self.tick % 4 == 0;
        self.tick = self.tick.wrapping_add(1);
        let tilt = o.tilt + ps.tilt_extra;
        let bright_hz = 150.0 + 12000.0 * (o.bright * ps.bright * (0.4 + 0.6 * self.vel)).powi(2);
        let nyq = sr * 0.45;
        let mut gsum = 0.0f32;
        for k in 0..M {
            let (ratio, lvl, dmul) = o.modes[k];
            let cents = wob_c
                * (0.6 * sin_turns(self.wob[0] + k as f32 * 0.137)
                    + 0.4 * sin_turns(self.wob[1] + k as f32 * 0.291));
            let f = f0 * ratio * (cents / 1200.0).exp2();
            let on = k < ps.modes && f > 22.0 && f < nyq;
            let w = TAU * f.min(nyq) / sr;
            if full || !on {
                if !on {
                    self.r[k] = 0.995;
                    self.g[k] = 0.0;
                    self.gn[k] = 0.0;
                    self.gc[k] = 0.0;
                } else {
                    let tf = (200.0 / f).powf(tilt).clamp(0.12, 5.0);
                    let mut t = ps.decay_s * o.length * dmul * tf;
                    t = t.clamp(0.02, 120.0);
                    let tr = (ps.release_s * tf.sqrt()).clamp(0.02, 60.0);
                    let t = t + (t.min(tr) - t) * self.rel;
                    let r = (-6.9078 / (t * sr)).exp();
                    self.r[k] = r;
                    let bw = 1.0 / (1.0 + (f / bright_hz) * (f / bright_hz)).sqrt();
                    let fg = formant_gain(o, f);
                    let g = lvl * bw * fg;
                    self.g[k] = g;
                    self.gn[k] = g * (2.0 * (1.0 - r * r)).sqrt();
                    self.gc[k] = g * (1.0 - r) * 2.0;
                    // Stereo: modes spread left and right in turn.
                    let side = if k % 2 == 0 { -1.0 } else { 1.0 };
                    let p = 0.5
                        + 0.5 * side * o.spread * ps.width.min(1.0) * (0.3 + 0.7 * k as f32 / 16.0);
                    let a = p * std::f32::consts::FRAC_PI_2;
                    self.pl[k] = a.cos();
                    self.pr[k] = a.sin();
                }
            }
            if on {
                gsum += self.g[k] * self.g[k];
            }
            let r = self.r[k];
            self.c[k] = r * w.cos();
            self.s[k] = r * w.sin();
        }
        if full {
            self.norm = 0.9 / (gsum.sqrt() + 0.05);
            // The brightness of the continuous drive.
            self.lp.set(sr, bright_hz * 0.8);
            self.hp.set(sr, (f0 * 0.5).max(80.0));
        }
        // Life: a held voice of an evolving part is touched again now and
        // then.
        if self.gate && ps.evolve > 0.05 && !self.sym {
            self.restrike_in -= dt;
            if self.restrike_in <= 0.0 {
                let a = 0.15 + 0.45 * ps.evolve * self.rand();
                let soft = if ps.excite == EX_STRIKE { 1.0 } else { 0.4 };
                self.strike(sr, a * soft * self.vel, 0.2);
                self.restrike_in = (14.0 - 10.0 * ps.evolve) * (0.5 + self.rand());
            }
        }
        // A quiet sympathetic voice rests at true zero, already on its
        // pitch for the next touch.
        self.live = self.busy();
        if self.sym && !self.live {
            self.zr = [0.0; M];
            self.zi = [0.0; M];
            self.energy = 0.0;
            self.note = self.target;
        }
        // Done?
        if !self.gate && !self.sym && !self.fading && self.env < 1e-4 && self.energy < 1e-9 {
            self.active = false;
        }
    }

    /// The touch a new note gets for the part's way of playing.
    pub fn strike_for(&mut self, sr: f32, ps: &PartSet) {
        let amt = match ps.excite {
            EX_STRIKE => 1.0,
            EX_BOW => 0.12,
            EX_SCRAPE => 0.2,
            _ => 0.0,
        };
        if amt > 0.0 {
            let v = self.vel;
            self.strike(sr, amt * v.powf(1.4), 0.3 + 0.7 * v);
        }
    }

    /// Render `n` samples (at most `CTRL`) and add them to `ol`/`or`
    /// times `gain`. `sym_in` is the sympathetic drive (mono) of this
    /// segment, when any.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        sr: f32,
        ps: &PartSet,
        gain: f32,
        ol: &mut [f32],
        or: &mut [f32],
        mono: &mut [f32],
        phantom: &mut [f32],
    ) {
        let n = ol.len();
        let dt = 1.0 / sr;
        let env_target = if self.gate && !self.sym { 1.0 } else { 0.0 };
        let env_c = if env_target > self.env {
            1.0 - (-dt / (ps.attack_s.max(0.001) * 0.4)).exp()
        } else {
            1.0 - (-dt / (ps.release_s.max(0.01) * 0.3)).exp()
        };
        let style = if ps.excite == EX_STRIKE {
            EX_BOW
        } else {
            ps.excite
        };
        // For a struck part the engine passes only the wheel's bowing.
        let base_p = ps.pressure.max(0.0);
        let pw = 0.12f32;
        let inc = self.f0 / sr;
        let crackle = ps.obj.crackle * 3.0 / sr;
        let rattle = ps.obj.rattle;
        let g_out = gain * self.norm * self.fade;
        let sym_c = self.sym_cont;
        let ph_amt = ps.phantom;
        let ph_div = if ps.phantom_depth == 0 { 0.5 } else { 0.25 };
        let ph_inc = self.f0 * ph_div / sr;
        let ph_on: [bool; 4] = std::array::from_fn(|h| self.f0 * ph_div * (h as f32 + 3.0) > 25.0);
        let fol_c = 1.0 - (-dt / 0.03).exp();
        for i in 0..n {
            self.env += (env_target - self.env) * env_c;
            let p = base_p * self.env;
            let wn = self.noise.next() * 1.73;
            // The touch.
            let mut imp = 0.0;
            if self.burst_pos < self.burst_len {
                let u = (self.burst_pos as f32 + 0.5) / self.burst_len as f32;
                imp = self.burst_amp * (std::f32::consts::PI * u).sin() * (1.0 + 0.5 * wn);
                self.burst_pos += 1;
            }
            if self.sym_imp > 0.0 {
                imp += self.sym_imp;
                self.sym_imp = 0.0;
            }
            if crackle > 0.0 && self.env + self.energy.sqrt() > 0.01 {
                let u = self.noise.next() * 0.5 + 0.5;
                if u < crackle {
                    imp += 0.04 * (0.3 + u / crackle) * self.vel;
                }
            }
            // The continuous drive.
            let (mut nz, mut coh) = (0.0f32, 0.0f32);
            if p > 1e-5 || sym_c > 1e-5 {
                match style {
                    EX_BOW => {
                        self.phase += inc * (1.0 + 0.002 * wn);
                        if self.phase >= 1.0 {
                            self.phase -= 1.0;
                        }
                        let pulse = if self.phase < pw {
                            0.5 - 0.5 * (TAU * self.phase / pw).cos()
                        } else {
                            0.0
                        };
                        coh = p * (pulse - pw * 0.5) / pw;
                        nz = p * 0.35 * wn;
                    }
                    EX_SCRAPE => {
                        let u = self.noise.next() * 0.5 + 0.5;
                        if u < (30.0 + 60.0 * p) / sr {
                            self.grain = 1.0;
                        }
                        self.grain *= 0.9985;
                        nz = p * wn * (0.12 + 1.0 * self.grain);
                    }
                    _ => {
                        // Breath: pinkish noise, a little pitch from the
                        // jet.
                        self.pink[0] = 0.997 * self.pink[0] + 0.03 * wn;
                        self.pink[1] = 0.96 * self.pink[1] + 0.12 * wn;
                        self.pink[2] = 0.6 * self.pink[2] + 0.4 * wn;
                        nz = p
                            * (0.3 * self.pink[0] + 0.5 * self.pink[1] + 0.8 * self.pink[2])
                            * 0.22;
                        self.phase += inc;
                        if self.phase >= 1.0 {
                            self.phase -= 1.0;
                        }
                        coh = p * 0.1 * sin_turns(self.phase);
                    }
                }
                // Sympathy: a quiet steady pull of noise into the modes.
                nz += sym_c * wn * 0.6;
                nz = self.lp.tick(nz);
                if style == EX_SCRAPE {
                    nz -= self.hp.tick(nz);
                }
            }
            let mut sl = 0.0f32;
            let mut sr2 = 0.0f32;
            let mut sm = 0.0f32;
            for k in 0..M {
                let x = self.g[k] * imp + self.gn[k] * nz + self.gc[k] * coh;
                let re = self.c[k] * self.zr[k] - self.s[k] * self.zi[k] + x;
                let im = self.s[k] * self.zr[k] + self.c[k] * self.zi[k];
                self.zr[k] = re;
                self.zi[k] = im;
                sl += self.pl[k] * im;
                sr2 += self.pr[k] * im;
                sm += im;
            }
            let mut yl = sl * g_out;
            let mut yr = sr2 * g_out;
            let ym = sm * g_out * 0.7;
            if rattle > 0.0 {
                let a = ym.abs();
                if a > 0.08 {
                    let b = rattle * (a - 0.08) * self.noise.next() * 1.6;
                    yl += b;
                    yr += b;
                }
            }
            ol[i] += yl;
            or[i] += yr;
            mono[i] += ym;
            // Summed sample by sample: the same sum at any block size.
            self.e_sum += ym * ym;
            if ph_amt > 0.0 {
                self.follow += (ym.abs() - self.follow) * fol_c;
                let a = self.follow * ph_amt * 1.4;
                let mut y = 0.0;
                for h in 0..4 {
                    self.ph[h] = (self.ph[h] + ph_inc * (h as f32 + 3.0)).fract();
                    if ph_on[h] {
                        y += [1.0, 0.8, 0.6, 0.45][h] * sin_turns(self.ph[h]);
                    }
                }
                phantom[i] += a * y;
            }
        }
        self.e_n += n as u32;
        self.g_last = g_out;
        // Keep the state clean of denormals and runaway.
        for k in 0..M {
            if !self.zr[k].is_finite() || !self.zi[k].is_finite() {
                self.zr = [0.0; M];
                self.zi = [0.0; M];
                break;
            }
        }
    }

    /// A start waits for the old note to fade (a stolen voice).
    pub fn deferred(&self) -> bool {
        self.pending.is_some()
    }

    /// A sympathetic touch from another voice.
    pub fn touch(&mut self, amount: f32) {
        self.sym_imp += amount;
        self.live = true;
    }

    /// Whether the engine renders the voice now.
    pub fn live(&self) -> bool {
        self.active && self.live
    }

    /// True while the voice should be rendered.
    pub fn busy(&self) -> bool {
        self.active
            && (self.gate
                || self.fading
                || self.energy > 1e-10
                || self.env > 1e-4
                || self.sym_imp > 0.0
                || self.sym_cont > 1e-4
                || self.burst_pos < self.burst_len)
    }
}

fn p_floor(p: f32) -> f32 {
    if p > 0.0 {
        1e-6
    } else {
        0.0
    }
}

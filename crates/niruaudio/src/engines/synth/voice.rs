//! One voice: three oscillators with unison and FM, a sub oscillator,
//! noise, two filters, three envelopes, per-voice LFOs and the modulation
//! matrix. Rendered in control slices of at most `CTRL` samples; anything
//! that moves (pitch, levels, cutoff, pan) is interpolated across a slice.
// The oscillator kernels walk several small parallel arrays by index.
#![allow(clippy::needless_range_loop)]
use super::dsp::*;
use super::tables::{mip_size, Table, Tables, FRAMES, MIPS, TOP, WAVE_TABLES};
use crate::dsp::Noise;

/// Samples per control tick.
pub const CTRL: usize = 16;
pub const MAX_UNI: usize = 7;
pub const UNI_COUNTS: [usize; 6] = [1, 2, 3, 4, 5, 7];
/// The oscillators' share of the voice level before the filters.
const MIX: f32 = 0.5;
/// The voice level after the filters.
const VOICE_GAIN: f32 = 1.0;

// Modulation sources (indices into `SOURCES`).
pub const SRC_LFO1: usize = 1;
pub const SRC_AMP: usize = 4;
pub const SRC_VEL: usize = 7;
pub const SRC_WHEEL: usize = 8;
pub const SRC_KEY: usize = 9;
pub const SRC_RANDOM: usize = 10;
pub const NSRC: usize = 11;

// Modulation destinations (indices into `DESTS`).
pub const D_PITCH: usize = 1;
pub const D_PITCH1: usize = 2;
pub const D_SHAPE1: usize = 5;
pub const D_FM: usize = 8;
pub const D_LEVEL1: usize = 9;
pub const D_NOISE: usize = 12;
pub const D_CUTOFF: usize = 13;
pub const D_CUTOFF1: usize = 14;
pub const D_RESO: usize = 16;
pub const D_VOWEL: usize = 17;
pub const D_DRIVE: usize = 18;
pub const D_PAN: usize = 19;
pub const D_AMP: usize = 20;
pub const D_RATE1: usize = 21;
pub const D_DETUNE: usize = 23;
pub const NDST: usize = 24;

/// Oscillator wave indices (`WAVES`).
pub const W_SAW: usize = 0;
pub const W_SQUARE: usize = 1;
pub const W_TRI: usize = 2;
pub const W_SINE: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OscFrame {
    pub wave: usize,
    pub shape: f32,
    /// Octave, semitone and fine offset in semitones.
    pub offset: f32,
    pub level: f32,
    pub uni: usize,
    pub detune: f32,
    /// Unison voice positions -1..1 (detune order).
    pub spread: [f32; MAX_UNI],
    /// Unison pan gains (left, right), normalised by the unison count.
    pub pan: [(f32, f32); MAX_UNI],
}

/// Everything the voices read for one control tick.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub sr: f32,
    pub inv_sr: f32,
    /// The highest frequency a band-limited table may reach (its alias
    /// lands above the audible band).
    pub alias_limit: f32,
    pub osc: [OscFrame; 3],
    pub fm_amount: f32,
    /// The modulating oscillator: 1 (osc 2) or 2 (osc 3).
    pub fm_src: usize,
    pub sub_level: f32,
    pub sub_oct: f32,
    pub sub_square: bool,
    pub noise_level: f32,
    pub noise_a: f32,
    pub noise_gain: f32,
    pub ftype: [usize; 2],
    pub cutoff_oct: [f32; 2],
    pub reso: [f32; 2],
    pub drive: [f32; 2],
    pub key: [f32; 2],
    pub fenv: [f32; 2],
    pub parallel: bool,
    pub vowel: f32,
    pub env: [EnvCoefs; 3],
    pub lfo_shape: [usize; 3],
    pub lfo_hz: [f64; 3],
    pub lfo_sync: [usize; 3],
    pub lfo_phase: [f32; 3],
    pub lfo_fade: [f32; 3],
    pub lfo_global: [bool; 3],
    /// Current values of the global LFOs.
    pub glfo: [f32; 3],
    pub slots: [(usize, usize, f32); 8],
    /// Pitch bend in semitones.
    pub bend: f32,
    pub wheel: f32,
    pub vel_sens: f32,
    pub drift: f32,
    pub spread: f32,
    pub glide_samples: f32,
}

/// How an oscillator reads its tables: c1 * t1(p) + c2 * t2(p + off).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plan {
    t1: Table,
    f1: usize,
    t2: Table,
    f2: usize,
    c1: f32,
    c2: f32,
    off: f32,
}

fn plan(wave: usize, shape: f32) -> Plan {
    let sh = shape.clamp(0.0, 1.0);
    let p = |t1, f1, t2, f2, c1, c2, off| Plan {
        t1,
        f1,
        t2,
        f2,
        c1,
        c2,
        off,
    };
    match wave {
        // Saw, morphing into a square (a second saw half a cycle later).
        W_SAW => p(Table::Saw, 0, Table::Saw, 0, 1.0, -sh, 0.5),
        // A pulse as the difference of two saws: band-limited PWM.
        W_SQUARE => {
            let w = 0.5 - 0.45 * sh;
            let g = 1.0 / (2.0 * (1.0 - w));
            p(Table::Saw, 0, Table::Saw, 0, g, -g, 1.0 - w)
        }
        W_TRI => p(Table::Tri, 0, Table::Saw, 0, 1.0 - sh, sh, 0.0),
        W_SINE => p(Table::Sine, 0, Table::Tri, 0, 1.0 - sh, sh, 0.0),
        _ => {
            let t = WAVE_TABLES[(wave - 4).min(WAVE_TABLES.len() - 1)];
            let x = sh * (FRAMES - 1) as f32;
            let fa = (x as usize).min(FRAMES - 2);
            let fr = x - fa as f32;
            p(t, fa, t, fa + 1, 1.0 - fr, fr, 0.0)
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct OscState {
    /// Unison phases, fixed point (2^32 = one cycle).
    ph: [u32; MAX_UNI],
    inc: f32,
    level: f32,
    plan_c: (f32, f32),
    plan_key: (usize, usize, usize),
}

/// One cycle as 2^32.
const CYCLE: f32 = 4_294_967_296.0;

#[inline(always)]
fn read(t: &[f32], size: f32, q: f32) -> f32 {
    let x = q * size;
    let i = (x as usize).min(t.len() - 2);
    let fr = x - i as f32;
    let a = t[i];
    let b = t[i + 1];
    a + (b - a) * fr
}

/// Read a cycle at a fixed-point phase: the top bits index, the rest
/// interpolate.
#[inline(always)]
fn read_fixed(t: &[f32], shift: u32, mask: u32, scale: f32, top: usize, q: u32) -> f32 {
    // `q >> shift` never exceeds `top`: the mask changes nothing.
    let i = (q >> shift) as usize & top;
    let fr = (q & mask) as i32 as f32 * scale;
    let a = t[i];
    let b = t[i + 1];
    a + (b - a) * fr
}

/// Per-sample ramps for one oscillator slice.
struct Ramps {
    lev: [f32; CTRL],
    c1: [f32; CTRL],
    c2: [f32; CTRL],
}

/// Render one oscillator (all its unison voices) into the slice buffers:
/// `c1 * a(p) + c2 * b(p + off)`, phase modulated by `pm` (cycles).
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn kernel<const TWO: bool, const PM: bool>(
    ph: &mut [u32; MAX_UNI],
    uni: usize,
    ratio: &[f32; MAX_UNI],
    pan: &[(f32, f32); MAX_UNI],
    inc0: f32,
    dinc: f32,
    n: usize,
    a: &[f32],
    b: &[f32],
    size: usize,
    off: f32,
    pm: &[f32; CTRL],
    rp: &Ramps,
    out_l: &mut [f32; CTRL],
    out_r: &mut [f32; CTRL],
    mono: &mut [f32; CTRL],
) {
    let inv = 1.0 / uni as f32;
    let shift = 32 - size.trailing_zeros();
    let mask = (1u32 << shift) - 1;
    let scale = 1.0 / (1u64 << shift) as f32;
    let off = (off * CYCLE) as u64 as u32;
    // The index of a phase is below `size` (its top bits), so the reads
    // below can be masked by `size - 1` without changing them; with the
    // cycles cut to `size + 1` the compiler then drops the index checks.
    let top = size - 1;
    let (a, b) = (&a[..top + 2], &b[..top + 2]);
    let n = n.min(CTRL);
    for j in 0..uni.min(MAX_UNI) {
        let mut p = ph[j];
        let r = ratio[j];
        let mut inc = (inc0 * r * CYCLE) as u32;
        let di = (dinc * r * CYCLE).clamp(-2.0e9, 2.0e9) as i32 as u32;
        let (gl, gr) = pan[j];
        for s in 0..n {
            p = p.wrapping_add(inc);
            inc = inc.wrapping_add(di);
            let q = if PM {
                p.wrapping_add((pm[s] * CYCLE) as i64 as u32)
            } else {
                p
            };
            let mut v = rp.c1[s] * read_fixed(a, shift, mask, scale, top, q);
            if TWO {
                v += rp.c2[s] * read_fixed(b, shift, mask, scale, top, q.wrapping_add(off));
            }
            mono[s] += v * inv;
            let lv = v * rp.lev[s];
            out_l[s] += lv * gl;
            out_r[s] += lv * gr;
        }
        ph[j] = p;
    }
}

pub struct Voice {
    pub active: bool,
    pub key: u8,
    pub vel: f32,
    /// The key is down (or held by Hold or the pedal).
    pub gate: bool,
    /// Fading out fast after being stolen or choked.
    pub dying: bool,
    fade: f32,
    fade_step: f32,
    pub age: u64,
    /// Current and target pitch (semitones), glide step per sample.
    pub pitch: f32,
    pub target: f32,
    glide_step: f32,
    pub env: [Env; 3],
    lfo: [Lfo; 3],
    random: f32,
    drift: [Drift; 3],
    osc: [OscState; 3],
    sub_ph: [u32; MAX_UNI],
    sub_inc: f32,
    sub_level: f32,
    noise: [Noise; 2],
    noise_lp: [f32; 2],
    filt: [[FilterState; 2]; 2],
    fc_prev: [FilterCoefs; 2],
    /// A filter slot that changed type starts its ramp from its new value.
    fc_fresh: [bool; 2],
    /// Each filter's drive and its gains (`drive_gains`), kept while the
    /// drive stands still.
    drive_memo: [(u32, (f32, f32)); 2],
    amp_prev: f32,
    pan_prev: (f32, f32),
    base_pan: f32,
    fresh: bool,
    seed: u32,
}

/// The unison detune ratios for `uni` voices at `cents` spread (a
/// second-order 2^x, exact to a fraction of a cent here).
fn ratios(o: &OscFrame, cents: f32) -> [f32; MAX_UNI] {
    let mut r = [1.0; MAX_UNI];
    for j in 0..o.uni {
        let x = o.spread[j] * cents * (std::f32::consts::LN_2 / 1200.0);
        r[j] = 1.0 + x + 0.5 * x * x;
    }
    r
}

impl Voice {
    pub fn new(seed: u32) -> Self {
        Voice {
            active: false,
            key: 0,
            vel: 0.0,
            gate: false,
            dying: false,
            fade: 1.0,
            fade_step: 0.0,
            age: 0,
            pitch: 60.0,
            target: 60.0,
            glide_step: 0.0,
            env: [Env::default(); 3],
            lfo: [Lfo::new(seed), Lfo::new(seed ^ 7), Lfo::new(seed ^ 13)],
            random: 0.0,
            drift: [
                Drift::new(seed ^ 0x11),
                Drift::new(seed ^ 0x22),
                Drift::new(seed ^ 0x33),
            ],
            osc: [OscState::default(); 3],
            sub_ph: [0; MAX_UNI],
            sub_inc: 0.0,
            sub_level: 0.0,
            noise: [Noise::new(seed | 1), Noise::new(seed.wrapping_mul(3) | 1)],
            noise_lp: [0.0; 2],
            filt: [
                [FilterState::new(), FilterState::new()],
                [FilterState::new(), FilterState::new()],
            ],
            fc_prev: [FilterCoefs::default(); 2],
            fc_fresh: [true; 2],
            drive_memo: [(0.0f32.to_bits(), drive_gains(0.0)); 2],
            amp_prev: 0.0,
            pan_prev: (0.0, 0.0),
            base_pan: 0.0,
            fresh: true,
            seed,
        }
    }

    /// Start a note on a free voice.
    pub fn start(&mut self, f: &Frame, key: u8, vel: f32, age: u64, seed: u32) {
        self.active = true;
        self.dying = false;
        self.fade = 1.0;
        self.key = key;
        self.vel = vel;
        self.gate = true;
        self.age = age;
        self.pitch = key as f32;
        self.target = key as f32;
        self.glide_step = 0.0;
        self.seed = seed;
        self.random = hash(seed ^ 0x5bd1);
        self.base_pan = 0.3 * hash(seed ^ 0x77);
        for e in self.env.iter_mut() {
            *e = Env::default();
            e.gate_on();
        }
        for (i, l) in self.lfo.iter_mut().enumerate() {
            l.restart(f.lfo_phase[i] as f64, seed.wrapping_add(i as u32 * 101));
        }
        for (i, o) in self.osc.iter_mut().enumerate() {
            o.ph[0] = 0;
            for j in 1..MAX_UNI {
                let x = 0.5 + 0.5 * hash(seed.wrapping_add((i * 8 + j) as u32));
                o.ph[j] = (x * CYCLE) as u64 as u32;
            }
        }
        self.sub_ph = [0; MAX_UNI];
        self.noise_lp = [0.0; 2];
        for (k, pair) in self.filt.iter_mut().enumerate() {
            for st in pair.iter_mut() {
                st.reset(f.ftype[k]);
            }
        }
        self.fresh = true;
    }

    /// Play another note on this voice (mono, legato, or the same key):
    /// envelopes restart from where they are unless `legato`.
    pub fn retrigger(&mut self, f: &Frame, key: u8, vel: f32, age: u64, glide: bool, legato: bool) {
        self.key = key;
        self.gate = true;
        self.age = age;
        self.target = key as f32;
        if glide && f.glide_samples > 0.0 {
            self.glide_step = (self.target - self.pitch).abs() / f.glide_samples;
        } else {
            self.pitch = self.target;
            self.glide_step = 0.0;
        }
        if !legato {
            self.vel = vel;
            for e in self.env.iter_mut() {
                e.gate_on();
            }
            for (i, l) in self.lfo.iter_mut().enumerate() {
                if !f.lfo_global[i] {
                    l.restart(f.lfo_phase[i] as f64, self.seed.wrapping_add(age as u32));
                }
            }
        }
    }

    /// Move to another key without retriggering (mono and legato return
    /// to a held key).
    pub fn glide_to(&mut self, f: &Frame, key: u8) {
        self.key = key;
        self.target = key as f32;
        if f.glide_samples > 0.0 {
            self.glide_step = (self.target - self.pitch).abs() / f.glide_samples;
        } else {
            self.pitch = self.target;
        }
    }

    pub fn release(&mut self) {
        self.gate = false;
        for e in self.env.iter_mut() {
            e.gate_off();
        }
    }

    /// Fade out within `samples` (stolen, choked, all notes off).
    pub fn kill(&mut self, samples: f32) {
        if !self.dying {
            self.dying = true;
            self.gate = false;
            self.fade_step = 1.0 / samples.max(1.0);
        }
    }

    /// The level shown on the keyboard and used to pick a voice to steal.
    pub fn level(&self) -> f32 {
        self.env[0].out as f32 * self.fade
    }

    /// Reset filter slot `k` (its type changed).
    pub fn reset_filter(&mut self, k: usize, ty: usize) {
        for st in self.filt[k].iter_mut() {
            st.reset(ty);
        }
        self.fc_fresh[k] = true;
    }

    /// Render `n` (<= CTRL) samples and add them to `out_l`, `out_r`.
    pub fn render(
        &mut self,
        f: &Frame,
        tables: &Tables,
        n: usize,
        out_l: &mut [f32; CTRL],
        out_r: &mut [f32; CTRL],
    ) {
        if !self.active || n == 0 {
            return;
        }
        let nf = n as f32;
        // ---- modulation sources and the matrix
        let mut src = [0.0f32; NSRC];
        for i in 0..3 {
            src[SRC_LFO1 + i] = if f.lfo_global[i] {
                f.glfo[i]
            } else {
                let fade = if f.lfo_fade[i] > 0.0 {
                    (self.lfo[i].age as f32 / f.lfo_fade[i]).min(1.0)
                } else {
                    1.0
                };
                self.lfo[i].value(f.lfo_shape[i]) * fade
            };
            src[SRC_AMP + i] = self.env[i].out as f32;
        }
        src[SRC_VEL] = self.vel;
        src[SRC_WHEEL] = f.wheel;
        src[SRC_KEY] = ((self.pitch - 60.0) / 48.0).clamp(-1.0, 1.0);
        src[SRC_RANDOM] = self.random;
        let mut d = [0.0f32; NDST];
        for &(s, t, a) in &f.slots {
            if s > 0 && t > 0 && s < NSRC && t < NDST {
                d[t] += a * src[s];
            }
        }
        // ---- per-voice LFOs (rates 1 and 2 can be modulated)
        for i in 0..3 {
            if !f.lfo_global[i] {
                let m = if i < 2 {
                    (d[D_RATE1 + i] * 4.0).exp2()
                } else {
                    1.0
                };
                self.lfo[i].advance(
                    f.lfo_hz[i] * m as f64 * nf as f64 * f.inv_sr as f64,
                    nf as f64,
                );
            }
        }
        // ---- pitch
        if self.glide_step > 0.0 {
            let step = self.glide_step * nf;
            if (self.target - self.pitch).abs() <= step {
                self.pitch = self.target;
                self.glide_step = 0.0;
            } else {
                self.pitch += step.copysign(self.target - self.pitch);
            }
        }
        let pm_semis = |a: f32| 24.0 * a * a.abs();
        let base = self.pitch + f.bend + pm_semis(d[D_PITCH]);
        let drift_amt = f.drift * 0.15;
        let mut drift = [0.0f32; 3];
        for i in 0..3 {
            drift[i] = self.drift[i].tick(nf, f.inv_sr) * drift_amt;
        }

        // ---- oscillators
        let mut bl = [0.0f32; CTRL];
        let mut br = [0.0f32; CTRL];
        let mut fmbuf = [0.0f32; CTRL];
        let mut scratch = [0.0f32; CTRL];
        let zero = [0.0f32; CTRL];
        let fm_on = f.fm_amount + d[D_FM] > 0.0;
        let order = if f.fm_src == 2 { [2, 1, 0] } else { [1, 2, 0] };
        let mut mod_hz: f32 = 0.0;
        for &i in &order {
            let o = &f.osc[i];
            let level = (o.level + d[D_LEVEL1 + i]).clamp(0.0, 1.0) * MIX;
            let is_mod = fm_on && i == f.fm_src;
            let st = &mut self.osc[i];
            if level <= 0.0 && st.level <= 0.0 && !is_mod {
                st.level = 0.0;
                continue;
            }
            let pl = plan(o.wave, o.shape + d[D_SHAPE1 + i]);
            let div = pl.t1.divisor();
            let semis = base + o.offset + pm_semis(d[D_PITCH1 + i]) + drift[i];
            let hz = pitch_hz(semis).min(0.45 * f.sr);
            let detune = (o.detune + d[D_DETUNE]).clamp(0.0, 1.0);
            let cents = 50.0 * detune * detune.sqrt();
            let ratio = ratios(o, cents);
            let mut inc = hz * f.inv_sr / div;
            // FM: phase modulation of osc 1 by the chosen oscillator, its
            // index limited so the sidebands stay below the alias band.
            let mut index = 0.0;
            let mut f_eff = hz / div * (1.0 + cents * 0.0006);
            if i == 0 && fm_on {
                let amt = (f.fm_amount + d[D_FM]).clamp(0.0, 1.0);
                let beta = amt * amt * 12.0;
                let room = ((0.45 * f.sr - hz) / mod_hz.max(1.0) - 1.0).max(0.0);
                let beta = beta.min(room);
                index = beta / std::f32::consts::TAU;
                f_eff = (hz + beta * mod_hz) / div;
            }
            if is_mod {
                mod_hz = hz;
            }
            let mip = ((TOP as f32 * f_eff / f.alias_limit).log2().ceil().max(0.0) as usize)
                .min(MIPS - 1);
            let a = tables.cycle(pl.t1, pl.f1, mip);
            let b = tables.cycle(pl.t2, pl.f2, mip);
            let size = mip_size(mip);
            let key = (pl.t1 as usize, pl.f1, o.wave);
            if self.fresh || st.plan_key != key {
                st.plan_c = (pl.c1, pl.c2);
                st.plan_key = key;
            }
            if self.fresh {
                st.inc = inc;
                st.level = level;
            }
            inc = inc.min(0.45);
            let mut rp = Ramps {
                lev: [0.0; CTRL],
                c1: [0.0; CTRL],
                c2: [0.0; CTRL],
            };
            for s in 0..n {
                let t = (s + 1) as f32 / nf;
                rp.lev[s] = st.level + (level - st.level) * t;
                rp.c1[s] = st.plan_c.0 + (pl.c1 - st.plan_c.0) * t;
                rp.c2[s] = st.plan_c.1 + (pl.c2 - st.plan_c.1) * t;
            }
            let two = pl.c2 != 0.0 || st.plan_c.1 != 0.0;
            let dinc = (inc - st.inc) / nf;
            let pm_on = i == 0 && index > 0.0;
            if pm_on {
                for s in 0..n {
                    fmbuf[s] *= index;
                }
            }
            // Osc 1 reads the modulator's buffer; the modulator fills it.
            let (pmref, monoref): (&[f32; CTRL], &mut [f32; CTRL]) = if pm_on {
                (&fmbuf, &mut scratch)
            } else if is_mod {
                (&zero, &mut fmbuf)
            } else {
                (&zero, &mut scratch)
            };
            let args = (&o.pan, st.inc, dinc, n, a, b, size, pl.off);
            match (two, pm_on) {
                (true, true) => kernel::<true, true>(
                    &mut st.ph, o.uni, &ratio, args.0, args.1, args.2, args.3, args.4, args.5,
                    args.6, args.7, pmref, &rp, &mut bl, &mut br, monoref,
                ),
                (true, false) => kernel::<true, false>(
                    &mut st.ph, o.uni, &ratio, args.0, args.1, args.2, args.3, args.4, args.5,
                    args.6, args.7, pmref, &rp, &mut bl, &mut br, monoref,
                ),
                (false, true) => kernel::<false, true>(
                    &mut st.ph, o.uni, &ratio, args.0, args.1, args.2, args.3, args.4, args.5,
                    args.6, args.7, pmref, &rp, &mut bl, &mut br, monoref,
                ),
                (false, false) => kernel::<false, false>(
                    &mut st.ph, o.uni, &ratio, args.0, args.1, args.2, args.3, args.4, args.5,
                    args.6, args.7, pmref, &rp, &mut bl, &mut br, monoref,
                ),
            }
            st.inc = inc;
            st.level = level;
            st.plan_c = (pl.c1, pl.c2);
        }

        // ---- sub oscillator (follows the played note)
        let sub_level = f.sub_level * MIX;
        if sub_level > 0.0 || self.sub_level > 0.0 {
            let hz = pitch_hz(base + f.sub_oct + drift[0]);
            let inc = (hz * f.inv_sr).min(0.45);
            if self.fresh {
                self.sub_inc = inc;
                self.sub_level = sub_level;
            }
            let mip =
                ((TOP as f32 * hz / f.alias_limit).log2().ceil().max(0.0) as usize).min(MIPS - 1);
            let (t1, c, off) = if f.sub_square {
                (Table::Saw, 1.0, 0.5)
            } else {
                (Table::Sine, 1.0, 0.0)
            };
            let a = tables.cycle(t1, 0, mip);
            let size = mip_size(mip);
            let mut rp = Ramps {
                lev: [0.0; CTRL],
                c1: [c; CTRL],
                c2: [-c; CTRL],
            };
            for s in 0..n {
                rp.lev[s] = self.sub_level + (sub_level - self.sub_level) * (s + 1) as f32 / nf;
            }
            let ratio = [1.0; MAX_UNI];
            let pan = [(1.0, 1.0); MAX_UNI];
            let dinc = (inc - self.sub_inc) / nf;
            if f.sub_square {
                kernel::<true, false>(
                    &mut self.sub_ph,
                    1,
                    &ratio,
                    &pan,
                    self.sub_inc,
                    dinc,
                    n,
                    a,
                    a,
                    size,
                    off,
                    &zero,
                    &rp,
                    &mut bl,
                    &mut br,
                    &mut scratch,
                );
            } else {
                kernel::<false, false>(
                    &mut self.sub_ph,
                    1,
                    &ratio,
                    &pan,
                    self.sub_inc,
                    dinc,
                    n,
                    a,
                    a,
                    size,
                    off,
                    &zero,
                    &rp,
                    &mut bl,
                    &mut br,
                    &mut scratch,
                );
            }
            self.sub_inc = inc;
            self.sub_level = sub_level;
        }

        // ---- noise (stereo, coloured by a one-pole low-pass)
        let nl = (f.noise_level + d[D_NOISE]).clamp(0.0, 1.0) * MIX * f.noise_gain;
        if nl > 0.0 {
            for s in 0..n {
                for c in 0..2 {
                    let w = self.noise[c].next();
                    self.noise_lp[c] += f.noise_a * (w - self.noise_lp[c]);
                }
                bl[s] += self.noise_lp[0] * nl;
                br[s] += self.noise_lp[1] * nl;
            }
        }

        // ---- filters
        let fenv = self.env[1].out as f32;
        let mut coefs = [FilterCoefs::default(); 2];
        for k in 0..2 {
            let ty = f.ftype[k];
            if ty == F_OFF {
                continue;
            }
            let oct = f.cutoff_oct[k]
                + f.key[k] * (self.pitch - 60.0) / 12.0
                + f.fenv[k] * 8.0 * fenv
                + 6.0 * (d[D_CUTOFF] + d[D_CUTOFF1 + k]);
            let fc = oct.clamp(3.0, 15.0).exp2();
            let drive = f.drive[k] + d[D_DRIVE];
            if self.drive_memo[k].0 != drive.to_bits() {
                self.drive_memo[k] = (drive.to_bits(), drive_gains(drive));
            }
            coefs[k] = design_driven(
                ty,
                f.sr,
                fc,
                f.reso[k] + d[D_RESO],
                self.drive_memo[k].1,
                f.vowel + d[D_VOWEL],
            );
            if self.fresh || self.fc_fresh[k] {
                self.fc_prev[k] = coefs[k];
                self.fc_fresh[k] = false;
            }
        }
        let [f1, f2] = f.ftype;
        let active = [f1 != F_OFF, f2 != F_OFF];
        if active[0] || active[1] {
            // Ramp the coefficients across the slice.
            let mut c1 = self.fc_prev[0];
            let mut c2 = self.fc_prev[1];
            let mut d1 = [0.0f32; NC];
            let mut d2 = [0.0f32; NC];
            for i in 0..NC {
                d1[i] = (coefs[0].v[i] - c1.v[i]) / nf;
                d2[i] = (coefs[1].v[i] - c2.v[i]) / nf;
            }
            let par = f.parallel && active[0] && active[1];
            // Only the coefficients the filters read ramp (the others are
            // never looked at; the next slice starts from `coefs`).
            let (u1, u2) = (coefs_used(f1), coefs_used(f2));
            let [fa, fb] = &mut self.filt;
            for s in 0..n {
                for i in 0..u1 {
                    c1.v[i] += d1[i];
                }
                for i in 0..u2 {
                    c2.v[i] += d2[i];
                }
                for (c, x) in [&mut bl[s], &mut br[s]].into_iter().enumerate() {
                    *x = if par {
                        0.7 * (fa[c].tick(f1, *x, &c1) + fb[c].tick(f2, *x, &c2))
                    } else {
                        let y = if active[0] {
                            fa[c].tick(f1, *x, &c1)
                        } else {
                            *x
                        };
                        if active[1] {
                            fb[c].tick(f2, y, &c2)
                        } else {
                            y
                        }
                    };
                }
            }
        }
        self.fc_prev = coefs;

        // ---- amplifier, pan, fade
        let vs = f.vel_sens;
        let velg = 1.0 - vs + vs * self.vel * self.vel;
        let amp = velg * (1.0 + d[D_AMP]).clamp(0.0, 2.0) * VOICE_GAIN;
        let pan = (self.base_pan * f.spread + d[D_PAN]).clamp(-1.0, 1.0);
        let pg = ((1.0 - pan).sqrt(), (1.0 + pan).sqrt());
        if self.fresh {
            self.amp_prev = amp;
            self.pan_prev = pg;
        }
        let ec = f.env;
        for s in 0..n {
            let t = (s + 1) as f32 / nf;
            let e = self.env[0].tick(&ec[0]);
            self.env[1].tick(&ec[1]);
            self.env[2].tick(&ec[2]);
            let g = e * (self.amp_prev + (amp - self.amp_prev) * t) * self.fade;
            let gl = self.pan_prev.0 + (pg.0 - self.pan_prev.0) * t;
            let gr = self.pan_prev.1 + (pg.1 - self.pan_prev.1) * t;
            out_l[s] += bl[s] * g * gl;
            out_r[s] += br[s] * g * gr;
            if self.dying {
                self.fade -= self.fade_step;
                if self.fade <= 0.0 {
                    self.fade = 0.0;
                }
            }
        }
        self.amp_prev = amp;
        self.pan_prev = pg;
        self.fresh = false;
        if (self.dying && self.fade <= 0.0) || self.env[0].done() {
            self.active = false;
            self.dying = false;
        }
    }
}

/// One sample of an oscillator's cycle at phase `p` (for the display).
pub fn plan_cycle(t: &Tables, wave: usize, shape: f32, mip: usize, size: usize, p: f32) -> f32 {
    let pl = plan(wave, shape);
    let a = t.cycle(pl.t1, pl.f1, mip);
    let b = t.cycle(pl.t2, pl.f2, mip);
    let s = size as f32;
    pl.c1 * read(a, s, fract(p)) + pl.c2 * read(b, s, fract(p + pl.off))
}

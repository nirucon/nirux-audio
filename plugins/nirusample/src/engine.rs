//! The sampler: voices, note handling and the three play modes.
//!
//! Classic plays the sample pitched across the keyboard from the root key,
//! once or looped (with a crossfade over the seam), forwards or backwards.
//! Granular reads short windowed grains around a playhead that moves at
//! 1 / stretch of real time (or stands still when frozen), so the pitch
//! comes from the key alone. Slice cuts the region into equal parts or at
//! transients and plays slice k on key C1 + k.
//!
//! Processing runs in control slices of at most `SUB` samples, split at
//! every note's offset: pitch, glide, bend, the LFO and the filter
//! coefficients move once per slice, the envelopes and the sample reads
//! per sample. Nothing here allocates, locks or does I/O.
use crate::dsp::*;
use crate::params::*;
use crate::sample::{herm, Lod, Sample, MAX_SLICES};
use niruaudio::plugin::{Note, NoteKind};

/// Physical voices: the playing limit (8, 12, 16) plus room for stolen
/// voices to fade out while the new note starts at once.
pub const POOL: usize = 20;
pub const MAX_GRAINS: usize = 24;
pub const SUB: usize = 16;
/// The level of one voice at full velocity (headroom for chords).
const VOICE_GAIN: f32 = 0.6;
/// Points in the grain window table.
const WIN: usize = 1024;

/// The grain window, sin^2 (Hann), with one guard point: built once.
fn window() -> &'static [f32] {
    static W: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    W.get_or_init(|| {
        (0..=WIN + 1)
            .map(|i| {
                let s = (std::f64::consts::PI * (i.min(WIN)) as f64 / WIN as f64).sin();
                (s * s) as f32
            })
            .collect()
    })
}

/// One grain.
#[derive(Clone, Copy, Debug, Default)]
struct Grain {
    on: bool,
    pos: f64,
    inc: f64,
    age: u32,
    len: u32,
    /// Window table steps per sample.
    step: f32,
    gl: f32,
    gr: f32,
    /// Samples into the current slice before it starts.
    delay: usize,
    /// The band-limited copy it reads (`pos` and `inc` in its frames).
    lvl: u8,
}

impl Grain {
    #[inline]
    fn window(&self, win: &[f32], age: u32) -> f32 {
        let x = age as f32 * self.step;
        let k = (x as usize).min(WIN);
        win[k] + (win[k + 1] - win[k]) * (x - k as f32)
    }

    /// Add this grain into `out_l`, `out_r` from its delay on. The window
    /// is interpolated in a straight line across the slice (16 samples of
    /// a grain at least 240 long: within half a percent).
    #[inline]
    fn run<const STEREO: bool>(
        &mut self,
        s: &Sample,
        win: &[f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
    ) {
        let n = out_l.len();
        let m = (n.saturating_sub(self.delay)).min((self.len - self.age) as usize);
        if m == 0 {
            self.delay = 0;
            return;
        }
        let w0 = self.window(win, self.age);
        let dw = (self.window(win, self.age + m as u32) - w0) / m as f32;
        let (gl, gr) = (self.gl, self.gr);
        let mut w = w0;
        let mut pos = self.pos;
        let inc = self.inc;
        let last = pos + inc * m as f64;
        let ol = &mut out_l[self.delay..self.delay + m];
        let or = &mut out_r[self.delay..self.delay + m];
        let lvl = self.lvl as usize;
        let (data, len) = s.level(lvl);
        if pos.min(last) >= 1.0 && pos.max(last) + 3.0 < len as f64 {
            // Inside the sample all the way: step in f32 from a whole
            // frame below every position of the slice (exact enough for
            // 16 steps; the f64 position is updated exactly below).
            let j0 = pos.min(last) as usize;
            let mut p = (pos - j0 as f64) as f32;
            let step = inc as f32;
            let (mut wl, mut wr) = (w * gl, w * gr);
            let (dl, dr) = (dw * gl, dw * gr);
            for (a, b) in ol.iter_mut().zip(or.iter_mut()) {
                let k = p as usize;
                let t = p - k as f32;
                let j = j0 + k;
                if STEREO {
                    let d = &data[2 * j - 2..2 * j + 6];
                    *a += herm(d[0], d[2], d[4], d[6], t) * wl;
                    *b += herm(d[1], d[3], d[5], d[7], t) * wr;
                } else {
                    let d = &data[j - 1..j + 3];
                    let v = herm(d[0], d[1], d[2], d[3], t);
                    *a += v * wl;
                    *b += v * wr;
                }
                p += step;
                wl += dl;
                wr += dr;
            }
            pos = last;
        } else {
            for (a, b) in ol.iter_mut().zip(or.iter_mut()) {
                let (x, y) = s.read_level(lvl, pos);
                *a += x * w * gl;
                *b += y * w * gr;
                pos += inc;
                w += dw;
            }
        }
        self.pos = pos;
        self.age += m as u32;
        if self.age >= self.len {
            self.on = false;
        }
        self.delay = 0;
    }
}

/// The settings of one block in engine units (positions in frames).
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub mode: usize,
    pub root: f32,
    pub tune: f32,
    pub s0: f64,
    pub s1: f64,
    pub looping: bool,
    pub l0: f64,
    pub l1: f64,
    pub xf: f64,
    pub reverse: bool,
    pub norm: f32,
    pub position: f64,
    pub spray: f64,
    pub grain_len: u32,
    pub interval: f32,
    pub scatter: f32,
    pub speed: f64,
    pub freeze: bool,
    pub grain_norm: f32,
    pub spread: f32,
    pub limit: usize,
    pub vmode: usize,
    pub glide: f32,
    pub bend_range: f32,
    pub vel_sens: f32,
    pub ftype: usize,
    pub cutoff: f32,
    pub reso: f32,
    pub fenv_oct: f32,
    pub keytrack: f32,
    pub lfo_shape: usize,
    pub lfo_rate: f32,
    pub lfo_semis: f32,
    pub lfo_oct: f32,
    pub lfo_pos: f64,
    /// Classic: TRIGGERS index (keys, one-shot, drum).
    pub trigger: usize,
}

impl Frame {
    pub fn new(v: &[f32], s: &Sample, sr: f32) -> Frame {
        let len = s.len as f64;
        let pct = |i: usize| (v[i] as f64 * 0.01).clamp(0.0, 1.0) * len;
        let min_len = 64f64.min(len);
        let s0 = pct(START).min(pct(END)).min(len - min_len);
        let s1 = pct(START).max(pct(END)).max(s0 + min_len).min(len);
        let l0 = pct(LOOP_START).min(pct(LOOP_END)).clamp(s0, s1);
        let l1 = pct(LOOP_START).max(pct(LOOP_END)).clamp(s0, s1);
        let mode = (v[MODE] as usize).min(2);
        let trigger = if mode == M_CLASSIC {
            (v.get(TRIGGER).copied().unwrap_or(0.0) as usize).min(T_DRUM)
        } else {
            T_KEYS
        };
        // A one-shot plays to its end: it never loops.
        let looping = mode == M_CLASSIC && trigger == T_KEYS && v[LOOP] >= 0.5 && l1 - l0 >= 32.0;
        let size_s = v[SIZE].max(1.0) * 0.001;
        let density = v[DENSITY].max(0.1);
        let overlap = (density * size_s).min(MAX_GRAINS as f32);
        Frame {
            mode,
            root: v[ROOT],
            tune: v[TRANSPOSE] + v[FINE] * 0.01,
            s0,
            s1,
            looping,
            l0,
            l1,
            xf: (v[XFADE] as f64 * 0.01).clamp(0.0, 1.0) * 0.5 * (l1 - l0),
            reverse: v[REVERSE] >= 0.5,
            norm: if v[NORMALIZE] >= 0.5 { s.norm } else { 1.0 },
            position: (v[POSITION] as f64 * 0.01).clamp(0.0, 1.0),
            spray: v[SPRAY].max(0.0) as f64 * 0.001 * sr as f64,
            grain_len: ((size_s * sr) as u32).max(16),
            interval: sr / density,
            scatter: v[SCATTER].max(0.0),
            speed: 1.0 / v[STRETCH].clamp(0.01, 1000.0) as f64,
            freeze: v[FREEZE] >= 0.5,
            grain_norm: 1.0 / (0.375 * overlap).max(1.0).sqrt(),
            spread: (v[WIDTH] * 0.006).clamp(0.0, 0.9),
            limit: VOICE_NUMBERS[(v[VOICES] as usize).min(VOICE_NUMBERS.len() - 1)],
            vmode: (v[VOICE_MODE] as usize).min(2),
            glide: v[GLIDE].max(0.0) * 0.001 * sr,
            bend_range: BEND_SEMIS[(v[BEND] as usize).min(BEND_SEMIS.len() - 1)],
            vel_sens: (v[VELOCITY] * 0.01).clamp(0.0, 1.0),
            ftype: (v[FILTER] as usize).min(4),
            cutoff: v[CUTOFF],
            reso: v[RESO] * 0.01,
            fenv_oct: v[FENV] * 0.05,
            keytrack: v[KEYTRACK] * 0.01,
            lfo_shape: (v[LFO_SHAPE] as usize).min(3),
            lfo_rate: v[LFO_RATE],
            lfo_semis: 12.0 * (v[LFO_PITCH] * 0.01).powi(2),
            lfo_oct: 3.0 * v[LFO_FILTER] * 0.01,
            lfo_pos: 0.25 * v[LFO_POS] as f64 * 0.01,
            trigger,
        }
    }
}

/// Per-slice values every voice reads.
struct Ctl {
    win: &'static [f32],
    bend: f32,
    lfo: f32,
    sr: f32,
    kill_step: f32,
    freeze_k: f64,
    fade_len: f64,
}

struct Voice {
    on: bool,
    key: u8,
    vel_gain: f32,
    released: bool,
    pedal: bool,
    order: u64,
    /// Semitones from the root (0 in Slice), gliding toward `target`.
    pitch: f32,
    target: f32,
    glide_step: f32,
    env: Env,
    fenv: Env,
    killing: bool,
    kill: f32,
    pos: f64,
    /// The region this voice plays (Slice: the slice; else start..end).
    r0: f64,
    r1: f64,
    head: f64,
    spawn_in: f32,
    grains: [Grain; MAX_GRAINS],
    rng: Rng,
    filt: [Filter; 2],
}

impl Voice {
    fn new(seed: u32) -> Self {
        Voice {
            on: false,
            key: 0,
            vel_gain: 1.0,
            released: false,
            pedal: false,
            order: 0,
            pitch: 0.0,
            target: 0.0,
            glide_step: 0.0,
            env: Env::default(),
            fenv: Env::default(),
            killing: false,
            kill: 1.0,
            pos: 0.0,
            r0: 0.0,
            r1: 0.0,
            head: 0.0,
            spawn_in: 0.0,
            grains: [Grain::default(); MAX_GRAINS],
            rng: Rng(seed.max(1)),
            filt: [Filter::default(); 2],
        }
    }

    fn stop(&mut self) {
        self.on = false;
        self.killing = false;
        self.env = Env::default();
        self.fenv = Env::default();
        for g in self.grains.iter_mut() {
            g.on = false;
        }
    }

    fn release(&mut self) {
        self.released = true;
        self.pedal = false;
        self.env.gate_off();
        self.fenv.gate_off();
    }

    /// Set the pitch target; glide over `glide` samples when asked.
    fn aim(&mut self, target: f32, glide: f32) {
        self.target = target;
        if glide > 1.0 {
            self.glide_step = (target - self.pitch).abs() / glide;
        } else {
            self.pitch = target;
            self.glide_step = 0.0;
        }
    }

    /// Where the voice reads now, as a frame (for the playhead display).
    fn shown(&self, mode: usize) -> f64 {
        if mode == M_GRANULAR {
            self.head
        } else {
            self.pos
        }
    }

    /// Render a slice of `out.len()` samples, adding into the outputs.
    #[allow(clippy::too_many_arguments)]
    fn render(
        &mut self,
        f: &Frame,
        s: &Sample,
        c: &Ctl,
        amp: &EnvCoefs,
        fenv: &EnvCoefs,
        out_l: &mut [f32],
        out_r: &mut [f32],
    ) {
        let n = out_l.len();
        // Pitch: glide, bend, the LFO.
        if self.glide_step > 0.0 {
            let d = self.target - self.pitch;
            let step = self.glide_step * n as f32;
            if d.abs() <= step {
                self.pitch = self.target;
                self.glide_step = 0.0;
            } else {
                self.pitch += step.copysign(d);
            }
        }
        let semis = self.pitch + f.tune + c.bend + c.lfo * f.lfo_semis;
        let ratio = ((semis / 12.0).exp2() as f64).clamp(1.0 / 256.0, 32.0);
        // The filter for this slice.
        let fe = self.fenv.out as f32;
        let coefs = if f.ftype != F_OFF {
            let oct =
                f.fenv_oct * fe + f.keytrack * (self.key as f32 - 60.0) / 12.0 + c.lfo * f.lfo_oct;
            design(
                f.ftype,
                c.sr,
                f.cutoff * oct.clamp(-12.0, 12.0).exp2(),
                f.reso,
            )
        } else {
            FilterCoefs::default()
        };
        let gain = self.vel_gain * VOICE_GAIN * f.norm;
        let dir = if f.reverse { -1.0 } else { 1.0 };
        let mut bl = [0.0f32; SUB];
        let mut br = [0.0f32; SUB];
        let granular = f.mode == M_GRANULAR;
        // Band-limited copies when playing far above the root.
        let lod = if granular { Lod::BASE } else { s.lod(ratio) };
        if granular {
            self.grains(f, s, c, semis, dir, &mut bl[..n], &mut br[..n]);
        }
        for i in 0..n {
            let (mut yl, mut yr, ended) = if granular {
                (bl[i], br[i], false)
            } else {
                self.play_tick(f, s, c, ratio * dir, &lod)
            };
            if ended {
                self.stop();
                return;
            }
            if f.ftype != F_OFF {
                yl = self.filt[0].tick(f.ftype, yl, &coefs);
                yr = self.filt[1].tick(f.ftype, yr, &coefs);
            }
            self.fenv.tick(fenv);
            let mut g = self.env.tick(amp) * gain;
            if self.killing {
                self.kill -= c.kill_step;
                if self.kill <= 0.0 {
                    self.stop();
                    return;
                }
                g *= self.kill;
            }
            out_l[i] += yl * g;
            out_r[i] += yr * g;
        }
        if self.env.done() {
            self.stop();
        }
    }

    /// Classic and Slice: one sample at increment `inc` (negative: backwards).
    #[inline]
    fn play_tick(
        &mut self,
        f: &Frame,
        s: &Sample,
        c: &Ctl,
        inc: f64,
        lod: &Lod,
    ) -> (f32, f32, bool) {
        let p = self.pos;
        let (mut l, mut r);
        if f.looping && f.mode == M_CLASSIC {
            let (l0, l1, x) = (f.l0, f.l1, f.xf);
            if inc > 0.0 {
                if x > 0.5 && p >= l1 - x && p < l1 {
                    // The seam: fade the end out and the start in.
                    let t = ((p - (l1 - x)) / x) as f32;
                    let (a, b) = (s.read_bl(p, lod), s.read_bl(l0 + (p - (l1 - x)), lod));
                    let (fo, fi) = (sin_t(0.25 + 0.25 * t), sin_t(0.25 * t));
                    l = a.0 * fo + b.0 * fi;
                    r = a.1 * fo + b.1 * fi;
                } else {
                    (l, r) = s.read_bl(p, lod);
                }
                let mut q = p + inc;
                if q >= l1 {
                    q = l0 + x + (q - l1);
                    if q >= l1 {
                        q = l0;
                    }
                }
                self.pos = q;
            } else {
                if x > 0.5 && p <= l0 + x && p > l0 {
                    let t = (((l0 + x) - p) / x) as f32;
                    let (a, b) = (s.read_bl(p, lod), s.read_bl(l1 - ((l0 + x) - p), lod));
                    let (fo, fi) = (sin_t(0.25 + 0.25 * t), sin_t(0.25 * t));
                    l = a.0 * fo + b.0 * fi;
                    r = a.1 * fo + b.1 * fi;
                } else {
                    (l, r) = s.read_bl(p, lod);
                }
                let mut q = p + inc;
                if q <= l0 {
                    q = l1 - x - (l0 - q);
                    if q <= l0 {
                        q = l1;
                    }
                }
                self.pos = q;
            }
            return (l, r, false);
        }
        // Once through the region, with a short fade at its far end.
        let left = if inc > 0.0 { self.r1 - p } else { p - self.r0 };
        if left <= 0.0 {
            return (0.0, 0.0, true);
        }
        (l, r) = s.read_bl(p, lod);
        if left < c.fade_len {
            let g = (left / c.fade_len) as f32;
            l *= g;
            r *= g;
        }
        self.pos = p + inc;
        (l, r, false)
    }

    /// Granular: move the playhead and start grains through the slice,
    /// then add every grain into `gl`, `gr` (zeroed by the caller).
    #[allow(clippy::too_many_arguments)]
    fn grains(
        &mut self,
        f: &Frame,
        s: &Sample,
        c: &Ctl,
        semis: f32,
        dir: f64,
        gl: &mut [f32],
        gr: &mut [f32],
    ) {
        let span = f.s1 - f.s0;
        let n = gl.len();
        for i in 0..n {
            if f.freeze {
                let p = (f.position + c.lfo as f64 * f.lfo_pos).clamp(0.0, 1.0);
                let target = f.s0 + p * span;
                self.head += (target - self.head) * c.freeze_k;
            } else {
                self.head += f.speed * dir;
                if self.head >= f.s1 {
                    self.head -= span;
                } else if self.head < f.s0 {
                    self.head += span;
                }
            }
            self.spawn_in -= 1.0;
            if self.spawn_in > 0.0 {
                continue;
            }
            self.spawn_in += f.interval * (1.0 + 0.25 * self.rng.bi());
            let Some(k) = self.grains.iter().position(|g| !g.on) else {
                continue;
            };
            let off = if f.freeze {
                0.0
            } else {
                c.lfo as f64 * f.lfo_pos * span
            };
            let p = self.head + off + f.spray * self.rng.bi() as f64;
            let p = f.s0 + (p - f.s0).rem_euclid(span);
            let st = semis + f.scatter * self.rng.bi();
            let pan = f.spread * self.rng.bi();
            let ginc = ((st / 12.0).exp2() as f64).clamp(1.0 / 256.0, 32.0);
            let lvl = s.grain_level(ginc);
            let scale = (-(lvl as f64)).exp2();
            self.grains[k] = Grain {
                on: true,
                pos: p * scale,
                inc: ginc * dir * scale,
                lvl: lvl as u8,
                age: 0,
                len: f.grain_len,
                step: WIN as f32 / f.grain_len as f32,
                gl: (1.0 - pan).sqrt() * f.grain_norm,
                gr: (1.0 + pan).sqrt() * f.grain_norm,
                delay: i,
            };
        }
        let stereo = s.channels == 2;
        for g in self.grains.iter_mut().filter(|g| g.on) {
            if stereo {
                g.run::<true>(s, c.win, gl, gr);
            } else {
                g.run::<false>(s, c.win, gl, gr);
            }
        }
    }
}

/// The sampler engine (no effects).
pub struct Engine {
    sr: f32,
    /// Note-offs held past the end of the last block (keys), released
    /// `late_at` samples into this one (see `process`).
    late: [u8; 16],
    late_n: usize,
    late_at: usize,
    win: &'static [f32],
    voices: Vec<Voice>,
    pub sample: Option<Box<Sample>>,
    order: u64,
    bend: f32,
    bend_target: f32,
    pedal: bool,
    stack: [u8; 16],
    stack_len: usize,
    mono: Option<usize>,
    lfo: Lfo,
    amp: EnvCoefs,
    fenv: EnvCoefs,
    env_key: [f32; 6],
    /// Slice boundaries in frames (`nslices + 1` of them).
    pub bounds: [f64; MAX_SLICES + 1],
    pub nslices: usize,
    slice_key: [f32; 6],
    pub slices_changed: bool,
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        Engine {
            sr,
            late: [0; 16],
            late_n: 0,
            late_at: 0,
            win: window(),
            voices: (0..POOL)
                .map(|k| Voice::new(0x1234_5677u32.wrapping_mul(k as u32 + 1)))
                .collect(),
            sample: None,
            order: 0,
            bend: 0.0,
            bend_target: 0.0,
            pedal: false,
            stack: [0; 16],
            stack_len: 0,
            mono: None,
            lfo: Lfo::new(0x5eed),
            amp: EnvCoefs::default(),
            fenv: EnvCoefs::default(),
            env_key: [f32::NAN; 6],
            bounds: [0.0; MAX_SLICES + 1],
            nslices: 0,
            slice_key: [f32::NAN; 6],
            slices_changed: true,
        }
    }

    pub fn reset(&mut self) {
        self.late_n = 0;
        for v in self.voices.iter_mut() {
            v.stop();
            v.filt = [Filter::default(); 2];
        }
        self.stack_len = 0;
        self.mono = None;
        self.bend = 0.0;
        self.bend_target = 0.0;
        self.pedal = false;
    }

    /// Put in a new sample (the old one is returned to be dropped
    /// elsewhere); every voice stops.
    pub fn swap_sample(&mut self, s: Option<Box<Sample>>) -> Option<Box<Sample>> {
        let old = std::mem::replace(&mut self.sample, s);
        self.sample_changed();
        old
    }

    /// `sample` was replaced: stop every voice, recompute the slices.
    pub fn sample_changed(&mut self) {
        for v in self.voices.iter_mut() {
            v.stop();
        }
        self.mono = None;
        self.stack_len = 0;
        self.slice_key = [f32::NAN; 6];
    }

    /// Voices sounding (not counting ones fading after a steal).
    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.on && !v.killing).count()
    }

    /// Voices with any sound at all.
    pub fn busy_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.on).count()
    }

    /// Read positions of the sounding voices as fractions of the sample.
    pub fn heads(&self, values: &[f32], out: &mut [f32]) -> usize {
        let Some(s) = self.sample.as_ref() else {
            return 0;
        };
        let mode = (values[MODE] as usize).min(2);
        let mut k = 0;
        for v in self.voices.iter().filter(|v| v.on && !v.killing) {
            if k >= out.len() {
                break;
            }
            out[k] = (v.shown(mode) / s.len.max(1) as f64) as f32;
            k += 1;
        }
        k
    }

    /// The playhead of the first grain voice (tests).
    pub fn first_head(&self) -> Option<f64> {
        self.voices.iter().find(|v| v.on).map(|v| v.head)
    }

    fn update_slices(&mut self, v: &[f32], f: &Frame) {
        let key = [
            v[SLICE_MODE],
            v[SLICES],
            v[SENS],
            f.s0 as f32,
            f.s1 as f32,
            self.sample.as_ref().map(|s| s.len as f32).unwrap_or(0.0),
        ];
        if key == self.slice_key {
            return;
        }
        self.slice_key = key;
        self.slices_changed = true;
        let Some(s) = self.sample.as_ref() else {
            self.nslices = 0;
            return;
        };
        let max = SLICE_NUMBERS[(v[SLICES] as usize).min(SLICE_NUMBERS.len() - 1)];
        let (s0, s1) = (f.s0, f.s1);
        if v[SLICE_MODE] < 0.5 {
            for (k, b) in self.bounds.iter_mut().enumerate().take(max + 1) {
                *b = s0 + (s1 - s0) * k as f64 / max as f64;
            }
            self.nslices = max;
            return;
        }
        // Transients: strength above a threshold set by the sensitivity.
        let thr = 30.0 - 0.27 * v[SENS].clamp(0.0, 100.0);
        let gap = (0.04 * self.sr) as f64;
        let mut n = 0;
        self.bounds[0] = s0;
        for &(at, strength) in s.onsets.iter() {
            let at = at as f64;
            if n + 1 >= max {
                break;
            }
            if at < s0 + gap * 0.5 || at > s1 - gap || strength < thr {
                continue;
            }
            if at - self.bounds[n] < gap {
                continue;
            }
            n += 1;
            self.bounds[n] = at;
        }
        // A hit right at the start belongs to the first slice.
        n += 1;
        self.bounds[n] = s1;
        self.nslices = n;
    }

    fn steal(&mut self, limit: usize) {
        let playing = self.active_voices();
        if playing < limit {
            return;
        }
        // Released voices go first (the quietest), then the oldest.
        let pick = self
            .voices
            .iter()
            .enumerate()
            .filter(|(_, v)| v.on && !v.killing && v.released)
            .min_by(|a, b| a.1.env.out.total_cmp(&b.1.env.out))
            .map(|(i, _)| i)
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.on && !v.killing)
                    .min_by_key(|(_, v)| v.order)
                    .map(|(i, _)| i)
            });
        if let Some(i) = pick {
            self.voices[i].killing = true;
        }
    }

    fn free_slot(&mut self) -> usize {
        if let Some(i) = self.voices.iter().position(|v| !v.on) {
            return i;
        }
        // Every slot busy: reuse the most faded one.
        let i = self
            .voices
            .iter()
            .enumerate()
            .min_by(|a, b| {
                let ka = if a.1.killing { a.1.kill } else { 2.0 };
                let kb = if b.1.killing { b.1.kill } else { 2.0 };
                ka.total_cmp(&kb)
            })
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.voices[i].stop();
        i
    }

    /// Start a voice in slot `i`.
    fn start(&mut self, i: usize, f: &Frame, key: u8, vel: f32, from_pitch: Option<f32>) -> bool {
        if self.sample.is_none() {
            return false;
        }
        let (r0, r1) = if f.mode == M_SLICE {
            let k = key.wrapping_sub(SLICE_KEY) as usize;
            if key < SLICE_KEY || k >= self.nslices {
                return false;
            }
            (self.bounds[k], self.bounds[k + 1])
        } else {
            (f.s0, f.s1)
        };
        self.order += 1;
        let target = if f.mode == M_SLICE || f.trigger == T_DRUM {
            0.0
        } else {
            key as f32 - f.root
        };
        let v = &mut self.voices[i];
        v.stop();
        v.on = true;
        v.key = key;
        v.vel_gain = 1.0 - f.vel_sens + f.vel_sens * vel * vel;
        v.released = false;
        v.pedal = false;
        v.order = self.order;
        v.kill = 1.0;
        v.r0 = r0;
        v.r1 = r1;
        v.pos = if f.reverse { r1 - 1.0 } else { r0 };
        v.head = r0 + f.position * (r1 - r0);
        v.spawn_in = 0.0;
        v.filt = [Filter::default(); 2];
        match from_pitch {
            Some(p) if f.glide > 1.0 => {
                v.pitch = p;
                v.aim(target, f.glide);
            }
            _ => v.aim(target, 0.0),
        }
        v.env.gate_on();
        v.fenv.gate_on();
        true
    }

    fn push_key(&mut self, key: u8) {
        self.remove_key(key);
        if self.stack_len == self.stack.len() {
            self.stack.copy_within(1.., 0);
            self.stack_len -= 1;
        }
        self.stack[self.stack_len] = key;
        self.stack_len += 1;
    }

    fn remove_key(&mut self, key: u8) {
        if let Some(i) = self.stack[..self.stack_len].iter().position(|&k| k == key) {
            self.stack.copy_within(i + 1..self.stack_len, i);
            self.stack_len -= 1;
        }
    }

    fn mono_voice(&self) -> Option<usize> {
        self.mono
            .filter(|&i| self.voices[i].on && !self.voices[i].killing)
    }

    fn note_on(&mut self, f: &Frame, key: u8, vel: f32) {
        if self.sample.is_none() {
            return;
        }
        if f.vmode == 0 {
            if f.mode == M_SLICE {
                // A slice retriggers itself.
                for v in self.voices.iter_mut().filter(|v| v.on && v.key == key) {
                    v.killing = true;
                }
            }
            self.steal(f.limit);
            let i = self.free_slot();
            self.start(i, f, key, vel, None);
            return;
        }
        let held = self.stack_len > 0;
        self.push_key(key);
        if let Some(i) = self.mono_voice() {
            let legato = f.vmode == 2 && held && !self.voices[i].released && f.mode != M_SLICE;
            if legato {
                let v = &mut self.voices[i];
                v.key = key;
                v.aim(key as f32 - f.root, f.glide);
                return;
            }
            // Mono: the old note fades out, the new one starts (gliding
            // from where the old one was).
            let from = self.voices[i].pitch;
            self.voices[i].killing = true;
            let j = self.free_slot();
            if self.start(j, f, key, vel, Some(from)) {
                self.mono = Some(j);
            }
            return;
        }
        let j = self.free_slot();
        if self.start(j, f, key, vel, None) {
            self.mono = Some(j);
        }
    }

    fn note_off(&mut self, f: &Frame, key: u8) {
        if f.trigger != T_KEYS && f.vmode == 0 {
            // A one-shot plays on to the end of the sample.
            return;
        }
        if f.vmode == 0 {
            let pedal = self.pedal;
            for v in self
                .voices
                .iter_mut()
                .filter(|v| v.on && !v.released && v.key == key)
            {
                if pedal {
                    v.pedal = true;
                } else {
                    v.release();
                }
            }
            return;
        }
        self.remove_key(key);
        let Some(i) = self.mono_voice() else {
            return;
        };
        if self.voices[i].key != key {
            return;
        }
        if self.stack_len > 0 {
            let back = self.stack[self.stack_len - 1];
            if f.mode == M_SLICE {
                let vel = 1.0;
                self.voices[i].killing = true;
                let j = self.free_slot();
                if self.start(j, f, back, vel, None) {
                    self.mono = Some(j);
                }
            } else {
                let v = &mut self.voices[i];
                v.key = back;
                v.aim(back as f32 - f.root, f.glide);
            }
        } else if self.pedal {
            self.voices[i].pedal = true;
        } else {
            self.voices[i].release();
        }
    }

    fn all_off(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.on) {
            v.killing = true;
        }
        self.stack_len = 0;
    }

    fn handle(&mut self, f: &Frame, n: &Note) {
        match n.kind {
            NoteKind::On { key, velocity } => self.note_on(f, key, velocity),
            NoteKind::Off { key, .. } => self.note_off(f, key),
            NoteKind::Choke { key } => {
                for v in self.voices.iter_mut().filter(|v| v.on && v.key == key) {
                    v.killing = true;
                }
                self.remove_key(key);
            }
            NoteKind::Bend(b) => self.bend_target = b.clamp(-1.0, 1.0),
            NoteKind::Cc(64, val) => {
                let down = val >= 0.5;
                if self.pedal && !down {
                    for v in self.voices.iter_mut().filter(|v| v.on && v.pedal) {
                        v.release();
                    }
                }
                self.pedal = down;
            }
            NoteKind::AllOff { .. } => self.all_off(),
            _ => {}
        }
    }

    /// Add the voices' sound for `l.len()` samples into `l` and `r`.
    pub fn process(&mut self, values: &[f32], notes: &[Note], l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let Some(frame) = self.sample.as_ref().map(|s| Frame::new(values, s, sr)) else {
            // Nothing to play: notes are dropped, voices are already off.
            return;
        };
        let f = &frame;
        let key = [
            values[ATTACK].max(1.0),
            values[DECAY],
            values[SUSTAIN],
            values[RELEASE],
            values[FATTACK],
            values[FDECAY],
        ];
        if key != self.env_key {
            self.env_key = key;
            self.amp = EnvCoefs::new(sr, key[0], key[1], key[2] * 0.01, key[3], 0.6);
            self.fenv = EnvCoefs::new(sr, key[4], key[5], 0.0, key[5], 0.6);
        }
        self.update_slices(values, f);
        let ctl0 = Ctl {
            win: self.win,
            bend: 0.0,
            lfo: 0.0,
            sr,
            kill_step: 1.0 / (0.004 * sr),
            freeze_k: 1.0 - (-1.0 / (0.03 * sr as f64)).exp(),
            fade_len: (0.003 * sr) as f64,
        };
        let n = l.len();
        let mut at = 0;
        let mut next = 0;
        // A note-off at the same instant as its note-on (a tap shorter
        // than the host's timing, or a zero-length note) waits a few
        // milliseconds: handled at once, the voice would release before
        // its attack ever started and the note would be silent.
        let gate = ((0.005 * sr) as usize).max(1);
        let mut held_until = 0;
        while at < n {
            if self.late_n > 0 && at >= self.late_at {
                for i in 0..self.late_n {
                    let key = self.late[i];
                    self.handle(
                        f,
                        &Note {
                            offset: at as u32,
                            kind: NoteKind::Off { key, velocity: 0.0 },
                            channel: 0,
                        },
                    );
                }
                self.late_n = 0;
            }
            let mut fresh = [0u64; 2];
            while at >= held_until && next < notes.len() && notes[next].offset as usize <= at {
                let nt = notes[next];
                match nt.kind {
                    NoteKind::On { key, .. } => {
                        let k = (key & 127) as usize;
                        fresh[k / 64] |= 1 << (k % 64);
                    }
                    NoteKind::Off { key, .. } => {
                        let k = (key & 127) as usize;
                        if fresh[k / 64] & (1 << (k % 64)) != 0 {
                            held_until = at + gate;
                            break;
                        }
                    }
                    _ => {}
                }
                self.handle(f, &nt);
                next += 1;
            }
            let mut end = (at + SUB).min(n);
            if next < notes.len() {
                end = end.min((notes[next].offset as usize).max(held_until).max(at + 1));
            }
            if self.late_n > 0 {
                end = end.min(self.late_at.max(at + 1));
            }
            let len = end - at;
            // Bend (smoothed over about 4 ms) and the LFO.
            let k = (len as f32 / (0.004 * sr)).min(1.0);
            self.bend += (self.bend_target - self.bend) * k;
            self.lfo.advance(f.lfo_rate as f64 * len as f64 / sr as f64);
            let ctl = Ctl {
                bend: self.bend * f.bend_range,
                lfo: self.lfo.value(f.lfo_shape),
                ..ctl0
            };
            if let Some(s) = self.sample.as_deref() {
                let (amp, fenv) = (&self.amp, &self.fenv);
                for v in self.voices.iter_mut().filter(|v| v.on) {
                    v.render(f, s, &ctl, amp, fenv, &mut l[at..end], &mut r[at..end]);
                }
            }
            at = end;
        }
        // Offs still held at the end of the block wait into the next one.
        let carry = held_until > n;
        if self.late_n > 0 {
            self.late_at = self.late_at.saturating_sub(n);
        }
        while next < notes.len() {
            let nt = notes[next];
            match nt.kind {
                NoteKind::Off { key, .. } if carry && self.late_n < self.late.len() => {
                    self.late[self.late_n] = key;
                    self.late_n += 1;
                    self.late_at = held_until - n;
                }
                _ => self.handle(f, &nt),
            }
            next += 1;
        }
    }
}

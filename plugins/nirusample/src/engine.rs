//! The sampler: voices, note handling and the three play modes.
//!
//! Classic plays the sample pitched across the keyboard from the root key,
//! once or looped (with a crossfade over the seam), forwards or backwards.
//! Granular reads short windowed grains around a playhead that moves at
//! 1 / stretch of real time (or stands still when frozen), so the pitch
//! comes from the key alone. Slice cuts the region into equal parts or at
//! transients and plays slice k on key C1 + k. Multi plays an
//! instrument pack: each note starts the zones of its key and velocity
//! (round robin in turn) in the chosen articulation, or in every
//! articulation of the mod wheel set with the wheel crossfading them;
//! samples loop inside their heads and stream from disk past them.
//!
//! Processing runs in control slices of at most `SUB` samples, split at
//! every note's offset: pitch, glide, bend, the LFO and the filter
//! coefficients move once per slice, the envelopes and the sample reads
//! per sample. Nothing here allocates, locks or does I/O.
use crate::dsp::*;
use crate::multi::inst::{Inst, Smp, Zone, MAX_LAYERS, MAX_XF, NO_ART, SLOTS};
use crate::multi::pack::ZoneLoop;
use crate::multi::Loaded;
use crate::params::*;
use crate::sample::{herm, Lod, Sample, MAX_SLICES};
use niruaudio::plugin::{Note, NoteKind};
use niruaudio::stream::{Pool, CHUNK};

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
    /// Multi: the chosen articulation, the mod wheel crossfade, and
    /// sustain by Freeze rather than the loop.
    pub art: usize,
    pub wheel_xf: bool,
    pub freeze_sustain: bool,
    /// Drum pieces: the layer crossfade (velocity steps), the velocity
    /// curve's exponent (1 straight), round robins in turn, CC4 picks the
    /// hi-hat's openness.
    pub layer_xf: f32,
    pub vel_curve: f32,
    pub rr_cycle: bool,
    pub hat_cc: bool,
}

impl Frame {
    /// The settings for a sample of `len` frames whose normalize gain is
    /// `norm` (Multi: any length, it uses no positions).
    pub fn new(v: &[f32], len: usize, norm: f32, sr: f32) -> Frame {
        let len = len as f64;
        let pct = |i: usize| (v[i] as f64 * 0.01).clamp(0.0, 1.0) * len;
        let min_len = 64f64.min(len);
        let s0 = pct(START).min(pct(END)).min(len - min_len);
        let s1 = pct(START).max(pct(END)).max(s0 + min_len).min(len);
        let l0 = pct(LOOP_START).min(pct(LOOP_END)).clamp(s0, s1);
        let l1 = pct(LOOP_START).max(pct(LOOP_END)).clamp(s0, s1);
        let mode = (v[MODE] as usize).min(M_MULTI);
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
            norm: if v[NORMALIZE] >= 0.5 { norm } else { 1.0 },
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
            art: v.get(ARTICULATION).copied().unwrap_or(0.0).max(0.0) as usize,
            wheel_xf: v.get(WHEEL_XF).copied().unwrap_or(0.0) >= 0.5,
            freeze_sustain: v.get(SUSTAIN_MODE).copied().unwrap_or(0.0) >= 0.5,
            layer_xf: v.get(LAYER_XF).copied().unwrap_or(0.0).clamp(0.0, 24.0),
            vel_curve: (-v
                .get(VEL_CURVE)
                .copied()
                .unwrap_or(0.0)
                .clamp(-100.0, 100.0)
                / 50.0)
                .exp2(),
            rr_cycle: v.get(RR_MODE).copied().unwrap_or(0.0) >= 0.5,
            hat_cc: v.get(HAT_CC4).copied().unwrap_or(0.0) >= 0.5,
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
    /// Multi: the mod wheel, 0..1 (smoothed).
    wheel: f32,
    /// Multi: the fade at a file's end, and Freeze's grain length,
    /// spray, and the step of its fade in.
    mfade_len: f64,
    fz_len: u32,
    fz_spray: f64,
    fz_step: f32,
}

/// Multi, Freeze: grains a layer has going at most, and their gain (sine
/// windows overlapping by half keep the power).
const FZ_GRAINS: usize = 3;
const FZ_GAIN: f32 = 0.85;

/// Multi: one zone a voice plays.
#[derive(Clone, Copy, Debug)]
struct Layer {
    zone: u32,
    /// Where it reads (frames at the host rate).
    pos: f64,
    /// Which of the voice's articulations it belongs to (the wheel gain).
    wheel: u8,
    /// Its own gain (drum pieces: the layer crossfade).
    vg: f32,
    /// Its stream slot (-1: none) and that slot's generation.
    slot: i16,
    gen: u32,
    /// The next chunk to hand back.
    next_done: u32,
    /// It reads only this far (the head, when no slot was free).
    limit: usize,
    done: bool,
    /// It has reached its loop start (Held: a release now keeps looping).
    entered: bool,
    /// Let go before its loop: it plays on into the file's own tail.
    free: bool,
    /// Freeze: the grain cloud has taken over (`fz_mix` 0..1 the fade into
    /// it), where it scans and which way, and the grains (on, pos, age).
    fz: bool,
    fz_mix: f32,
    scan: f64,
    sdir: f64,
    spawn: f32,
    grains: [(bool, f64, u32); FZ_GRAINS],
}

impl Default for Layer {
    fn default() -> Self {
        Layer {
            zone: 0,
            pos: 0.0,
            wheel: 0,
            vg: 1.0,
            slot: -1,
            gen: 0,
            next_done: 0,
            limit: 0,
            done: true,
            entered: false,
            free: false,
            fz: false,
            fz_mix: 0.0,
            scan: 0.0,
            sdir: 1.0,
            spawn: 0.0,
            grains: [(false, 0.0, 0); FZ_GRAINS],
        }
    }
}

/// What a layer reads beyond the head: its slot, generation and limit.
#[derive(Clone, Copy)]
struct Rd {
    slot: i16,
    gen: u32,
    limit: usize,
}

/// Frame `i` of channel `c` of a sample: from its head, or from the
/// layer's stream chunk (silence and an underrun when it is not there).
#[inline]
fn frame_at(s: &Smp, pool: &Pool, ly: &Rd, i: i64, c: usize, under: &mut u32) -> f32 {
    if i < 0 || i as usize >= s.frames {
        return 0.0;
    }
    let i = i as usize;
    let c = c.min(s.chans - 1);
    if i < s.head_len {
        return s.head[c * s.head_len + i];
    }
    if ly.slot < 0 || i >= ly.limit.max(s.head_len) {
        return 0.0;
    }
    let k = i - s.head_len;
    match pool.chunk(ly.slot as usize, ly.gen, (k / CHUNK) as u32) {
        Some(ch) => ch[c * CHUNK + k % CHUNK],
        None => {
            *under += 1;
            0.0
        }
    }
}

/// Hermite read at `p` (both channels; mono samples give the same twice).
#[inline]
fn read_multi(s: &Smp, pool: &Pool, ly: &Rd, p: f64, under: &mut u32) -> (f32, f32) {
    let i = p.floor();
    let t = (p - i) as f32;
    let i = i as i64;
    if i >= 1 && (i + 2) < s.head_len as i64 {
        let j = i as usize;
        let h = s.head_len;
        let d = &s.head[j - 1..j + 3];
        let l = herm(d[0], d[1], d[2], d[3], t);
        if s.chans > 1 {
            let d = &s.head[h + j - 1..h + j + 3];
            return (l, herm(d[0], d[1], d[2], d[3], t));
        }
        return (l, l);
    }
    let f = |c: usize, u: &mut u32| {
        herm(
            frame_at(s, pool, ly, i - 1, c, u),
            frame_at(s, pool, ly, i, c, u),
            frame_at(s, pool, ly, i + 1, c, u),
            frame_at(s, pool, ly, i + 2, c, u),
            t,
        )
    };
    let l = f(0, under);
    if s.chans > 1 {
        (l, f(1, under))
    } else {
        (l, l)
    }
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
    /// Multi: the zones it plays.
    multi: bool,
    layers: [Layer; MAX_LAYERS],
    /// Articulations crossfaded by the wheel (1: no crossfade).
    wheel_n: u8,
    /// The voice's level besides velocity (VOICE_GAIN; 1 for drum pieces,
    /// which play their samples at their own level).
    level: f32,
    /// The fade when it is stopped (per sample; 0: the 4 ms default).
    kill_step: f32,
    /// Drum pieces: its articulation (`NO_ART` for others), whether it
    /// rings (a closing hi-hat chokes it), whether it is a cymbal
    /// (aftertouch chokes it).
    dart: u8,
    rings: bool,
    cym: bool,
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
            multi: false,
            layers: [Layer::default(); MAX_LAYERS],
            wheel_n: 1,
            level: VOICE_GAIN,
            kill_step: 0.0,
            dart: NO_ART,
            rings: false,
            cym: false,
        }
    }

    fn stop(&mut self) {
        self.on = false;
        self.killing = false;
        self.kill_step = 0.0;
        self.env = Env::default();
        self.fenv = Env::default();
        for g in self.grains.iter_mut() {
            g.on = false;
        }
        // (Stream slots are handed back by the engine's sweep.)
        for ly in self.layers.iter_mut() {
            ly.done = true;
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

    /// Multi: render a slice of the voice's zones (see `render`).
    #[allow(clippy::too_many_arguments)]
    fn render_multi(
        &mut self,
        f: &Frame,
        ld: &Loaded,
        c: &Ctl,
        amp: &EnvCoefs,
        fenv: &EnvCoefs,
        out_l: &mut [f32],
        out_r: &mut [f32],
        under: &mut u32,
    ) {
        let n = out_l.len();
        let inst: &Inst = &ld.inst;
        let pool: &Pool = &ld.pool;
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
        // The wheel's gain for each articulation (equal power between the
        // two it sits between).
        let mut wg = [1.0f32; MAX_XF];
        let m = self.wheel_n.max(1) as usize;
        if m > 1 {
            let p = c.wheel.clamp(0.0, 1.0) * (m - 1) as f32;
            for (j, g) in wg.iter_mut().enumerate().take(m) {
                let d = (j as f32 - p).abs().min(1.0);
                *g = (d * std::f32::consts::FRAC_PI_2).cos().max(0.0);
            }
        }
        let held = !self.released || self.pedal;
        let bend = f.tune + c.bend + c.lfo * f.lfo_semis;
        let mut bl = [0.0f32; SUB];
        let mut br = [0.0f32; SUB];
        let mut alive = false;
        let freeze = f.freeze_sustain;
        let rng = &mut self.rng;
        for ly in self.layers.iter_mut() {
            if ly.done {
                continue;
            }
            let Some(z) = inst.zones.get(ly.zone as usize) else {
                ly.done = true;
                continue;
            };
            let Some(s) = inst.samples.get(z.sample as usize) else {
                ly.done = true;
                continue;
            };
            let semis = (self.pitch - z.center) * z.keytrack + bend;
            let inc = ((semis / 12.0).exp2() as f64).clamp(1.0 / 256.0, 32.0);
            let g = z.gain * ly.vg * wg[(ly.wheel as usize).min(MAX_XF - 1)];
            let rd = Rd {
                slot: ly.slot,
                gen: ly.gen,
                limit: ly.limit,
            };
            // The loop it plays now, if any.
            if z.looping == ZoneLoop::Held && !held && !ly.entered {
                ly.free = true;
            }
            let lp = match z.looping {
                ZoneLoop::Continuous => Some((z.l0, z.l1, z.xf)),
                ZoneLoop::Sustain if held => Some((z.l0, z.l1, z.xf)),
                ZoneLoop::Held if !ly.free => s.cell.get(),
                _ => None,
            };
            let lp = lp.filter(|l| l.1 - l.0 >= 32.0 && l.1 <= s.head_len as f64);
            let end = if ly.limit < s.frames {
                ly.limit as f64
            } else {
                s.frames as f64
            };
            // Freeze needs room for its grains in the loop.
            let glen = c.fz_len;
            let fz_ok = freeze
                && z.looping == ZoneLoop::Held
                && lp.is_some_and(|l| l.1 - l.0 > 3.0 * glen as f64 * inc);
            if !fz_ok {
                ly.fz = false;
            }
            for i in 0..n {
                let p = ly.pos;
                let (mut a, mut b) = (0.0f32, 0.0f32);
                if let Some((l0, l1, xf)) = lp {
                    if p >= l0 {
                        if !ly.entered {
                            ly.entered = true;
                        }
                        if fz_ok && !ly.fz {
                            ly.fz = true;
                            ly.fz_mix = 0.0;
                            ly.scan = p;
                            ly.sdir = 1.0;
                            ly.spawn = 0.0;
                        }
                    }
                    if !(ly.fz && ly.fz_mix >= 1.0) {
                        // The seam: the frames before the loop end fade
                        // (equal power) into the frames before its start.
                        let len = l1 - l0;
                        let x = xf.min(l0).min(0.5 * len);
                        if x > 0.5 && p >= l1 - x && p < l1 {
                            let t = ((p - (l1 - x)) / x) as f32;
                            let u = read_multi(s, pool, &rd, p, under);
                            let v = read_multi(s, pool, &rd, p - len, under);
                            let (fo, fi) = (sin_t(0.25 + 0.25 * t), sin_t(0.25 * t));
                            a = u.0 * fo + v.0 * fi;
                            b = u.1 * fo + v.1 * fi;
                        } else {
                            (a, b) = read_multi(s, pool, &rd, p, under);
                        }
                        let mut q = p + inc;
                        if q >= l1 {
                            q -= len;
                            if q >= l1 || q < 0.0 {
                                q = l0;
                            }
                        }
                        ly.pos = q;
                    } else {
                        ly.pos = p;
                    }
                    if ly.fz {
                        // Grains from a position scanning slowly through
                        // the loop, sprayed a little; faded in over 0.2 s.
                        let top = l1 - glen as f64 * inc - 2.0;
                        ly.scan += 0.25 * ly.sdir;
                        if ly.scan >= top {
                            ly.scan = top;
                            ly.sdir = -1.0;
                        } else if ly.scan <= l0 {
                            ly.scan = l0;
                            ly.sdir = 1.0;
                        }
                        ly.spawn -= 1.0;
                        if ly.spawn <= 0.0 {
                            ly.spawn += 0.5 * glen as f32 * (1.0 + 0.1 * rng.bi());
                            if let Some(k) = ly.grains.iter().position(|g| !g.0) {
                                let at = (ly.scan + c.fz_spray * rng.bi() as f64).clamp(l0, top);
                                ly.grains[k] = (true, at, 0);
                            }
                        }
                        let (mut ga, mut gb) = (0.0f32, 0.0f32);
                        for gr in ly.grains.iter_mut().filter(|g| g.0) {
                            let w = c.win[((gr.2 as usize * WIN) / glen as usize).min(WIN)];
                            let (u, v) = read_multi(s, pool, &rd, gr.1, under);
                            ga += u * w;
                            gb += v * w;
                            gr.1 += inc;
                            gr.2 += 1;
                            if gr.2 >= glen {
                                gr.0 = false;
                            }
                        }
                        if ly.fz_mix < 1.0 {
                            ly.fz_mix = (ly.fz_mix + c.fz_step).min(1.0);
                        }
                        let m = ly.fz_mix;
                        let straight = sin_t(0.25 + 0.25 * m);
                        let k = sin_t(0.25 * m) * FZ_GAIN;
                        a = a * straight + ga * k;
                        b = b * straight + gb * k;
                    }
                } else {
                    let left = end - 1.0 - p;
                    if left <= 0.0 {
                        ly.done = true;
                        break;
                    }
                    (a, b) = read_multi(s, pool, &rd, p, under);
                    // A file cut while it sounds ends with a short fade
                    // (a drum hit plays its own tail to the end, as
                    // NIRUDRUMS: only one cut short by streaming fades).
                    let cut = self.dart == NO_ART || end < s.frames as f64;
                    if cut && left < c.mfade_len {
                        let k = (left / c.mfade_len) as f32;
                        a *= k;
                        b *= k;
                    }
                    ly.pos = p + inc;
                }
                bl[i] += a * g;
                br[i] += b * g;
            }
            // Chunks behind the read position go back to the pool (a
            // loop stays inside the head, so only a free run gets here).
            if ly.slot >= 0 {
                let need = ly.pos.floor() as i64 - 2 - s.head_len as i64;
                while need >= 0 && (ly.next_done as i64 + 1) * CHUNK as i64 <= need {
                    pool.done(ly.slot as usize, ly.gen, ly.next_done);
                    ly.next_done += 1;
                }
            }
            alive |= !ly.done;
        }
        let gain = self.vel_gain * self.level;
        let kstep = if self.kill_step > 0.0 {
            self.kill_step
        } else {
            c.kill_step
        };
        for i in 0..n {
            let (mut yl, mut yr) = (bl[i], br[i]);
            if f.ftype != F_OFF {
                yl = self.filt[0].tick(f.ftype, yl, &coefs);
                yr = self.filt[1].tick(f.ftype, yr, &coefs);
            }
            self.fenv.tick(fenv);
            let mut g = self.env.tick(amp) * gain;
            if self.killing {
                self.kill -= kstep;
                if self.kill <= 0.0 {
                    self.stop();
                    return;
                }
                g *= self.kill;
            }
            out_l[i] += yl * g;
            out_r[i] += yr * g;
        }
        if !alive || self.env.done() {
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
    /// Multi: the instrument, its stream slots, the round robin turns
    /// (per articulation and key) and the mod wheel.
    pub multi: Option<Box<Loaded>>,
    pub streamer: Option<std::sync::Arc<crate::multi::Streamer>>,
    slot_used: [bool; SLOTS],
    slot_gen: [u32; SLOTS],
    turns: Box<[[u32; 128]; 32]>,
    wheel: f32,
    wheel_target: f32,
    /// Drum pieces: the hi-hat's openness from CC4 (0 closed, 1 open),
    /// the last round robin per key (+1; 0 none) and the random state.
    hat_open: f32,
    last_take: [u8; 128],
    rr_rng: u32,
    last_mode: usize,
    /// Stream reads that came too late (counted, shown by the editor).
    pub underruns: u32,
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
            multi: None,
            streamer: None,
            slot_used: [false; SLOTS],
            slot_gen: [0; SLOTS],
            turns: Box::new([[0; 128]; 32]),
            wheel: 0.0,
            wheel_target: 0.0,
            hat_open: 0.0,
            last_take: [0; 128],
            rr_rng: 0x2545_f491,
            last_mode: usize::MAX,
            underruns: 0,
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
        self.sweep_slots();
    }

    /// Hand back the stream slots of layers that ended.
    fn sweep_slots(&mut self) {
        let pool = self.multi.as_deref().map(|m| &*m.pool);
        for v in self.voices.iter_mut() {
            for ly in v.layers.iter_mut() {
                if ly.slot >= 0 && (ly.done || !v.on) {
                    let s = ly.slot as usize;
                    if let Some(p) = pool {
                        if s < p.len() {
                            p.stop(s);
                        }
                    }
                    if s < SLOTS {
                        self.slot_used[s] = false;
                    }
                    ly.slot = -1;
                }
            }
        }
    }

    /// The instrument was replaced (its pool with it): every voice stops.
    pub fn multi_changed(&mut self) {
        for v in self.voices.iter_mut() {
            v.stop();
            for ly in v.layers.iter_mut() {
                ly.slot = -1;
            }
        }
        self.slot_used = [false; SLOTS];
        self.mono = None;
        self.stack_len = 0;
        // The same piece plays the same takes from the start (offline
        // renders are repeatable).
        self.last_take = [0; 128];
        self.rr_rng = 0x2545_f491;
        self.turns.iter_mut().for_each(|t| *t = [0; 128]);
    }

    /// The stream pool of the instrument (tests, offline waits).
    pub fn pool(&self) -> Option<std::sync::Arc<Pool>> {
        self.multi.as_ref().map(|m| m.pool.clone())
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
        self.sweep_slots();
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
        let mode = (values[MODE] as usize).min(M_MULTI);
        if mode == M_MULTI {
            // Multi: the keys that sound, as fractions of the keyboard.
            let mut k = 0;
            for v in self.voices.iter().filter(|v| v.on && !v.killing && v.multi) {
                if k >= out.len() {
                    break;
                }
                out[k] = v.key as f32 / 127.0;
                k += 1;
            }
            return k;
        }
        let Some(s) = self.sample.as_ref() else {
            return 0;
        };
        let mut k = 0;
        for v in self
            .voices
            .iter()
            .filter(|v| v.on && !v.killing && !v.multi)
        {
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
        if f.mode == M_MULTI {
            return self.start_multi(i, f, key, vel, from_pitch);
        }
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
        self.free_layers(i);
        let v = &mut self.voices[i];
        v.stop();
        v.multi = false;
        v.level = VOICE_GAIN;
        v.dart = NO_ART;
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

    /// Hand back the stream slots of voice `i` (about to be reused).
    fn free_layers(&mut self, i: usize) {
        let pool = self.multi.as_deref().map(|m| &*m.pool);
        for ly in self.voices[i].layers.iter_mut() {
            if ly.slot >= 0 {
                let s = ly.slot as usize;
                if let Some(p) = pool {
                    if s < p.len() {
                        p.stop(s);
                    }
                }
                if s < SLOTS {
                    self.slot_used[s] = false;
                }
                ly.slot = -1;
            }
            ly.done = true;
        }
    }

    /// Multi: start voice `i` on the zones of `key` at `vel`.
    fn start_multi(
        &mut self,
        i: usize,
        f: &Frame,
        key: u8,
        vel: f32,
        from_pitch: Option<f32>,
    ) -> bool {
        if self.multi.as_deref().is_some_and(|m| m.inst.drum.is_some()) {
            return self.start_drum(i, f, key, vel);
        }
        self.free_layers(i);
        let Some(ld) = self.multi.as_deref() else {
            return false;
        };
        let inst: &Inst = &ld.inst;
        let pool: &Pool = &ld.pool;
        let v127 = (vel * 127.0).round().clamp(1.0, 127.0) as u8;
        let arts = inst.playing(f.art, f.wheel_xf);
        let mut layers = [Layer::default(); MAX_LAYERS];
        let mut nl = 0;
        let mut choke = [0u32; MAX_LAYERS];
        for (j, &a) in arts.iter().enumerate().take(MAX_XF) {
            let a = a as usize;
            let t = &mut self.turns[a % 32][(key & 127) as usize];
            let mut picked = [0u32; MAX_LAYERS];
            let m = inst.select(a, key, v127, *t, &mut picked);
            if m > 0 {
                *t = t.wrapping_add(1);
            }
            for &zi in picked.iter().take(m) {
                if nl >= MAX_LAYERS {
                    break;
                }
                let z: &Zone = &inst.zones[zi as usize];
                let smp = &inst.samples[z.sample as usize];
                choke[nl] = z.group;
                layers[nl] = Layer {
                    zone: zi,
                    pos: z.offset,
                    wheel: j as u8,
                    limit: smp.frames,
                    done: false,
                    ..Layer::default()
                };
                if smp.streamed() {
                    match (0..pool.len().min(SLOTS)).find(|&s| !self.slot_used[s]) {
                        Some(s) => {
                            self.slot_used[s] = true;
                            self.slot_gen[s] = self.slot_gen[s].wrapping_add(1).max(1);
                            pool.start(s, self.slot_gen[s], z.sample);
                            layers[nl].slot = s as i16;
                            layers[nl].gen = self.slot_gen[s];
                            if let Some(st) = self.streamer.as_ref() {
                                st.kick.store(true, std::sync::atomic::Ordering::Release);
                            }
                        }
                        None => layers[nl].limit = smp.head_len,
                    }
                }
                nl += 1;
            }
        }
        if nl == 0 {
            return false;
        }
        // Choke groups: this note stops the zones whose off_by is its group.
        for &g in choke.iter().take(nl).filter(|&&g| g != 0) {
            for (k, v) in self.voices.iter_mut().enumerate() {
                if k != i
                    && v.on
                    && v.multi
                    && v.layers.iter().any(|ly| {
                        !ly.done
                            && inst
                                .zones
                                .get(ly.zone as usize)
                                .is_some_and(|z| z.off_by == g)
                    })
                {
                    v.killing = true;
                }
            }
        }
        self.order += 1;
        let v = &mut self.voices[i];
        v.stop();
        v.layers = layers;
        v.multi = true;
        v.level = VOICE_GAIN;
        v.dart = NO_ART;
        v.wheel_n = arts.len().clamp(1, MAX_XF) as u8;
        v.on = true;
        v.key = key;
        v.vel_gain = 1.0 - f.vel_sens + f.vel_sens * vel * vel;
        v.released = false;
        v.pedal = false;
        v.order = self.order;
        v.kill = 1.0;
        v.filt = [Filter::default(); 2];
        match from_pitch {
            Some(p) if f.glide > 1.0 => {
                v.pitch = p;
                v.aim(key as f32, f.glide);
            }
            _ => v.aim(key as f32, 0.0),
        }
        v.env.gate_on();
        v.fenv.gate_on();
        true
    }

    /// Drum pieces: start voice `i` on `key` at `vel`: the articulation
    /// of the key (or, with CC4 on, the hi-hat articulation the pedal's
    /// openness picks), the velocity layer (two near a boundary with the
    /// layer crossfade), a round robin take (at random, never the last
    /// one, or in turn), chokes, and at most four voices of one
    /// articulation (six of a cymbal), as NIRUDRUMS. One-shot: the hit
    /// plays to its end; the amp envelope starts at full level.
    fn start_drum(&mut self, i: usize, f: &Frame, key: u8, vel: f32) -> bool {
        self.free_layers(i);
        let sr = self.sr;
        let Some(ld) = self.multi.as_deref() else {
            return false;
        };
        let inst: &Inst = &ld.inst;
        let pool: &Pool = &ld.pool;
        let Some(dr) = inst.drum.as_ref() else {
            return false;
        };
        let mut key = key & 127;
        let mut ai = dr.key_art[key as usize];
        if ai == NO_ART {
            return false;
        }
        if f.hat_cc && dr.desc.arts[ai as usize].2.is_some() {
            if let Some(k) = dr.key_for_open(self.hat_open) {
                key = k;
                ai = dr.key_art[k as usize];
            }
        }
        let v = vel.clamp(0.0, 1.0).powf(f.vel_curve);
        let v127 = (v * 127.0).clamp(1.0, 127.0);
        let Some((_, _, takes)) = inst.drum_layer(key, v127.round() as u8) else {
            return false;
        };
        let turn = if f.rr_cycle {
            let t = &mut self.turns[0][key as usize];
            let now = *t;
            *t = t.wrapping_add(1);
            now
        } else if takes <= 1 {
            0
        } else {
            // xorshift: a take other than the last one.
            let mut x = self.rr_rng;
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.rr_rng = x;
            let n = takes as u32;
            let last = self.last_take[key as usize];
            let k = if last == 0 {
                x % n
            } else {
                (last as u32 + x % (n - 1)) % n
            };
            self.last_take[key as usize] = k as u8 + 1;
            k
        };
        let mut picked = [(0u32, 0.0f32); MAX_LAYERS];
        let m = inst.select_drum(key, v127, f.layer_xf, turn, &mut picked);
        if m == 0 {
            return false;
        }
        // Too many of one articulation: the oldest fades in 30 ms.
        let limit = if dr.desc.cymbal { 6 } else { 4 };
        let same = self
            .voices
            .iter()
            .filter(|v| v.on && !v.killing && v.multi && v.dart == ai)
            .count();
        if same >= limit {
            if let Some(o) = (0..self.voices.len())
                .filter(|&k| {
                    let v = &self.voices[k];
                    k != i && v.on && !v.killing && v.multi && v.dart == ai
                })
                .min_by_key(|&k| self.voices[k].order)
            {
                self.voices[o].killing = true;
                self.voices[o].kill_step = 1.0 / (0.03 * sr);
            }
        }
        let mut layers = [Layer::default(); MAX_LAYERS];
        let mut choke = [0u32; MAX_LAYERS];
        let mut nl = 0;
        for &(zi, g) in picked.iter().take(m) {
            let z: &Zone = &inst.zones[zi as usize];
            let smp = &inst.samples[z.sample as usize];
            choke[nl] = z.group;
            layers[nl] = Layer {
                zone: zi,
                pos: z.offset,
                vg: g,
                limit: smp.frames,
                done: false,
                ..Layer::default()
            };
            if smp.streamed() {
                match (0..pool.len().min(SLOTS)).find(|&s| !self.slot_used[s]) {
                    Some(s) => {
                        self.slot_used[s] = true;
                        self.slot_gen[s] = self.slot_gen[s].wrapping_add(1).max(1);
                        pool.start(s, self.slot_gen[s], z.sample);
                        layers[nl].slot = s as i16;
                        layers[nl].gen = self.slot_gen[s];
                        if let Some(st) = self.streamer.as_ref() {
                            st.kick.store(true, std::sync::atomic::Ordering::Release);
                        }
                    }
                    None => layers[nl].limit = smp.head_len,
                }
            }
            nl += 1;
        }
        // Chokes: this hit stops the voices whose zones are off_by its
        // group, over the pack's choke fade (no click).
        let cstep = 1.0 / (dr.desc.choke_s.max(0.003) * sr);
        for &g in choke.iter().take(nl).filter(|&&g| g != 0) {
            for (k, v) in self.voices.iter_mut().enumerate() {
                if k != i
                    && v.on
                    && v.multi
                    && v.layers.iter().any(|ly| {
                        !ly.done
                            && inst
                                .zones
                                .get(ly.zone as usize)
                                .is_some_and(|z| z.off_by == g)
                    })
                {
                    if !v.killing || (v.kill_step > 0.0 && v.kill_step < cstep) {
                        v.kill_step = cstep;
                    }
                    v.killing = true;
                }
            }
        }
        let rings = dr.rings.get(ai as usize).copied().unwrap_or(false);
        let cym = dr.desc.cymbal;
        self.order += 1;
        let v_gain = if f.vel_sens <= 0.0 {
            1.0
        } else {
            v.clamp(0.02, 1.0).powf(2.0 * f.vel_sens)
        };
        let vo = &mut self.voices[i];
        vo.stop();
        vo.layers = layers;
        vo.multi = true;
        vo.level = 1.0;
        vo.dart = ai;
        vo.rings = rings;
        vo.cym = cym;
        vo.wheel_n = 1;
        vo.on = true;
        vo.key = key;
        vo.vel_gain = v_gain;
        vo.released = false;
        vo.pedal = false;
        vo.order = self.order;
        vo.kill = 1.0;
        vo.filt = [Filter::default(); 2];
        vo.aim(key as f32, 0.0);
        vo.env.gate_on();
        // A hit starts at full level (the sample has its own attack).
        vo.env.out = 1.0;
        vo.env.stage = crate::dsp::Stage::Decay;
        vo.fenv.gate_on();
        true
    }

    /// Drum pieces: fade the voices `f` picks over `secs`.
    fn drum_choke(&mut self, secs: f32, f: impl Fn(&Voice) -> bool) {
        let step = 1.0 / (secs.max(0.003) * self.sr);
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.on && v.multi && v.dart != NO_ART)
        {
            if f(v) {
                if !v.killing || (v.kill_step > 0.0 && v.kill_step < step) {
                    v.kill_step = step;
                }
                v.killing = true;
            }
        }
    }

    fn is_drum(&self, f: &Frame) -> bool {
        f.mode == M_MULTI && self.multi.as_deref().is_some_and(|m| m.inst.drum.is_some())
    }

    /// The pitch a key aims at: semitones from the root (Classic,
    /// Granular), or the key itself (Multi).
    fn target(f: &Frame, key: u8) -> f32 {
        if f.mode == M_MULTI {
            key as f32
        } else {
            key as f32 - f.root
        }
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
        if f.mode == M_MULTI {
            if self.multi.is_none() {
                return;
            }
        } else if self.sample.is_none() {
            return;
        }
        if f.vmode == 0 || self.is_drum(f) {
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
                v.aim(Self::target(f, key), f.glide);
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
        if self.is_drum(f) {
            // A drum hit plays to its end.
            return;
        }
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
                v.aim(Self::target(f, back), f.glide);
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
            NoteKind::Cc(1, val) => self.wheel_target = val.clamp(0.0, 1.0),
            NoteKind::Cc(4, val) => {
                // The hi-hat pedal (0 open, 1 closed, as e-drums send it).
                let open = 1.0 - val.clamp(0.0, 1.0);
                if f.hat_cc && self.is_drum(f) && open < 0.15 && self.hat_open >= 0.15 {
                    self.drum_choke(0.035, |v| v.rings);
                }
                self.hat_open = open;
            }
            NoteKind::Pressure(p) if p > 0.5 && self.is_drum(f) => {
                // Grabbing a cymbal.
                self.drum_choke(0.05, |v| v.cym);
            }
            NoteKind::PolyPressure { key, value } if value > 0.5 && self.is_drum(f) => {
                self.drum_choke(0.05, |v| v.cym && v.key == key);
            }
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
        let mode = (values[MODE] as usize).min(M_MULTI);
        if mode != self.last_mode {
            // Another engine: what the last one played stops.
            if self.last_mode != usize::MAX {
                for v in self.voices.iter_mut() {
                    v.stop();
                }
                self.sweep_slots();
                self.mono = None;
                self.stack_len = 0;
            }
            self.last_mode = mode;
        }
        let frame = if mode == M_MULTI {
            self.multi
                .as_ref()
                .map(|_| Frame::new(values, 1 << 24, 1.0, sr))
        } else {
            self.sample
                .as_ref()
                .map(|s| Frame::new(values, s.len, s.norm, sr))
        };
        let Some(frame) = frame else {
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
            wheel: 0.0,
            mfade_len: (0.015 * sr) as f64,
            fz_len: ((0.2 * sr) as u32).max(64),
            fz_spray: (0.015 * sr) as f64,
            fz_step: 1.0 / (0.2 * sr),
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
            let kw = (len as f32 / (0.01 * sr)).min(1.0);
            self.wheel += (self.wheel_target - self.wheel) * kw;
            self.lfo.advance(f.lfo_rate as f64 * len as f64 / sr as f64);
            let ctl = Ctl {
                bend: self.bend * f.bend_range,
                lfo: self.lfo.value(f.lfo_shape),
                wheel: self.wheel,
                ..ctl0
            };
            if f.mode == M_MULTI {
                if let Some(ld) = self.multi.as_deref() {
                    let (amp, fenv) = (&self.amp, &self.fenv);
                    let mut under = 0;
                    for v in self.voices.iter_mut().filter(|v| v.on && v.multi) {
                        v.render_multi(
                            f,
                            ld,
                            &ctl,
                            amp,
                            fenv,
                            &mut l[at..end],
                            &mut r[at..end],
                            &mut under,
                        );
                    }
                    self.underruns = self.underruns.wrapping_add(under);
                }
            } else if let Some(s) = self.sample.as_deref() {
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
        if mode == M_MULTI {
            self.sweep_slots();
        }
    }
}

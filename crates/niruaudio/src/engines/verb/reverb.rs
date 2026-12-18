//! The NIRUVERB engine: pre-delay, early reflections, input diffusion and a
//! 16-line feedback delay network with modulated lines, an allpass in every
//! line, three-band decay, drive and a pitch layer inside the loop.
// The tank walks 16 parallel arrays by line index; that reads best as is.
#![allow(clippy::needless_range_loop)]
use super::params::*;
use super::spaces::{self, Space, Taps, MAX_TAPS, TABLE};
use crate::dsp::{db_to_gain, gain_to_db, Biquad, Noise, Shape};
use crate::shared::Shared;

pub const N: usize = 16;
/// Control rate: coefficients are updated every `TICK` samples.
const TICK: usize = 32;
/// Live wet level history for the display (slots in `Shared::scope`).
pub const HIST: usize = 96;
/// Scope slot: a counter that moves when the history moved.
pub const SCOPE_COUNT: usize = HIST;
/// Scope slot: ducking in dB.
pub const SCOPE_DUCK: usize = HIST + 1;
pub const SCOPE_LEN: usize = HIST + 2;
/// Seconds of audio per history slot.
pub const HOP_SECONDS: f32 = 0.0625;
/// The longest pre-delay (ms).
const MAX_PREDELAY_MS: f32 = 500.0;
/// Floats between the end of one tank line (or allpass) and the next:
/// five cache lines, so the 16 lines start in 16 different cache sets.
const STRIDE_PAD: usize = 80;
/// The longest Swell (the build-up of the tail).
const MAX_SWELL_MS: f32 = 1500.0;
/// Input taps that spread the way into the tank over the Swell time.
const SWELL_TAPS: usize = 12;
/// A new Swell spread crossfades in over this long (ms): the taps never
/// glide (a glide pitched them far off and clicked when Swell moved).
const SWELL_FADE_MS: f32 = 20.0;
/// The pitch shifter's window (s).
const SHIFT_WINDOW: f32 = 0.06;
/// The highest loop gain a frozen tank gets (guards against slow growth
/// from rounding while it holds for minutes).
const FREEZE_GAIN: f32 = 0.999_995;

/// Output and input patterns: four orthogonal rows of a 16 x 16 Hadamard
/// matrix, scaled to unit length.
fn pattern(mask: usize) -> [f32; N] {
    let mut p = [0.0; N];
    for (i, v) in p.iter_mut().enumerate() {
        *v = if (i & mask).count_ones() % 2 == 0 {
            0.25
        } else {
            -0.25
        };
    }
    p
}

/// The pitch layer's pickup: unit length and not a Hadamard row, so the
/// shifted sound spreads over every line.
const PICKUP: [f32; N] = {
    let s = [
        1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0, -1.0, 1.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0, -1.0,
    ];
    let mut p = [0.0f32; N];
    let mut i = 0;
    while i < N {
        p[i] = s[i] * 0.25;
        i += 1;
    }
    p
};

/// Each line's modulation rate relative to the space's base rate.
const RATE_SPREAD: [f32; N] = [
    0.61, 1.37, 0.83, 1.12, 0.71, 1.58, 0.94, 1.23, 0.66, 1.45, 0.77, 1.05, 0.88, 1.31, 1.01, 0.73,
];

#[inline]
fn fwht16(x: &mut [f32; N]) {
    let mut h = 1;
    while h < N {
        let mut i = 0;
        while i < N {
            for j in i..i + h {
                let a = x[j];
                let b = x[j + h];
                x[j] = a + b;
                x[j + h] = a - b;
            }
            i += h * 2;
        }
        h *= 2;
    }
    for v in x.iter_mut() {
        *v *= 0.25;
    }
}

/// A smooth tanh-like curve, exact 1 at |x| = 3.
#[inline]
fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Linear-interpolated read `d` samples behind write position `w`.
#[inline]
fn read_lin(buf: &[f32], mask: usize, w: usize, d: f32) -> f32 {
    // One length check here lets the two masked reads go unchecked.
    let buf = &buf[..=mask];
    let di = d as usize;
    let f = d - di as f32;
    let a = buf[w.wrapping_sub(di) & mask];
    let b = buf[w.wrapping_sub(di + 1) & mask];
    a + f * (b - a)
}

/// A value ramped linearly between control ticks.
#[derive(Clone, Copy, Debug, Default)]
struct Smooth {
    v: f32,
    inc: f32,
}

impl Smooth {
    fn new(v: f32) -> Self {
        Smooth { v, inc: 0.0 }
    }
    /// Head towards `target` with one-pole coefficient `k` per tick.
    fn aim(&mut self, target: f32, k: f32) {
        if k >= 1.0 {
            self.jump(target);
            return;
        }
        let mut next = self.v + (target - self.v) * k;
        if (target - next).abs() < 1e-6 {
            next = target;
        }
        self.inc = (next - self.v) / TICK as f32;
    }
    fn jump(&mut self, v: f32) {
        self.v = v;
        self.inc = 0.0;
    }
    #[inline]
    fn next(&mut self) -> f32 {
        self.v += self.inc;
        self.v
    }
}

/// A Schroeder allpass with a fractional (gliding) delay.
struct Diffuser {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
}

impl Diffuser {
    fn new(max: usize) -> Self {
        let n = (max + 4).next_power_of_two();
        Diffuser {
            buf: vec![0.0; n],
            mask: n - 1,
            w: 0,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32, d: f32, g: f32) -> f32 {
        let dv = read_lin(&self.buf, self.mask, self.w, d);
        let v = x + g * dv;
        self.buf[self.w & self.mask] = v;
        self.w = self.w.wrapping_add(1);
        dv - g * v
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

/// A two-tap granular pitch shifter (sin² crossfades).
struct Shifter {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
    phase: f32,
    win: f32,
    lp: f32,
    lp_a: f32,
    hp: f32,
    hp_a: f32,
}

impl Shifter {
    fn new(sr: f32) -> Self {
        let win = SHIFT_WINDOW * sr;
        let n = (win as usize + 8).next_power_of_two();
        Shifter {
            buf: vec![0.0; n],
            mask: n - 1,
            w: 0,
            phase: 0.0,
            win,
            lp: 0.0,
            lp_a: 1.0 - (-std::f32::consts::TAU * 6500.0 / sr).exp(),
            hp: 0.0,
            hp_a: 1.0 - (-std::f32::consts::TAU * 70.0 / sr).exp(),
        }
    }

    #[inline]
    fn tick(&mut self, x: f32, ratio: f32) -> f32 {
        self.buf[self.w & self.mask] = x;
        self.phase += (1.0 - ratio) / self.win;
        self.phase -= self.phase.floor();
        let mut p2 = self.phase + 0.5;
        if p2 >= 1.0 {
            p2 -= 1.0;
        }
        let w1 = 0.5 - 0.5 * (std::f32::consts::TAU * self.phase).cos();
        let a = read_lin(&self.buf, self.mask, self.w, 1.0 + self.phase * self.win);
        let b = read_lin(&self.buf, self.mask, self.w, 1.0 + p2 * self.win);
        self.w = self.w.wrapping_add(1);
        let y = w1 * a + (1.0 - w1) * b;
        self.lp += self.lp_a * (y - self.lp);
        self.hp += self.hp_a * (self.lp - self.hp);
        self.lp - self.hp
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.lp = 0.0;
        self.hp = 0.0;
    }
}

pub struct Reverb {
    sr: f32,
    // The tank: 16 lines in one buffer, and their allpasses.
    tank: Vec<f32>,
    lsize: usize,
    /// The distance from one line (or allpass) to the next in its buffer:
    /// the size and a few cache lines more. Lines a power of two apart
    /// would put every line's sample `w` in the same cache set, so the 16
    /// writes of a sample would keep pushing each other out.
    lstride: usize,
    astride: usize,
    lmask: usize,
    apbuf: Vec<f32>,
    asize: usize,
    amask: usize,
    w: usize,
    len: [f32; N],
    len_inc: [f32; N],
    aplen: [f32; N],
    aplen_inc: [f32; N],
    interp: [f32; N],
    band_lo: [f32; N],
    band_mid: [f32; N],
    g_lo: [f32; N],
    g_mid: [f32; N],
    g_hi: [f32; N],
    a_lo: f32,
    a_hi: f32,
    // Modulation: a rotating phasor per line with drifting rates.
    lfo_c: [f32; N],
    lfo_s: [f32; N],
    drift: [f32; N],
    rot: [(f32, f32); N],
    noise: Noise,
    depth: Smooth,
    // Input: pre-delay and early reflections share one buffer per side.
    pre: [Vec<f32>; 2],
    pmask: usize,
    pre_d: Smooth,
    /// Swell: the spread of the input taps (samples) and their blend.
    swell_t: Smooth,
    swell_g: Smooth,
    swell_norm: f32,
    /// The spread the taps read now (samples), the one fading in, the
    /// fade's position (0: none) and its step per sample; the target.
    sw_a: f32,
    sw_b: f32,
    sw_x: f32,
    sw_step: f32,
    sw_target: f32,
    taps: [Taps; 2],
    tap_pos: [[f32; MAX_TAPS]; 2],
    /// `tap_pos` split once per tick: the whole samples and the fraction
    /// (what `read_lin` takes apart on every read).
    tap_int: [[usize; MAX_TAPS]; 2],
    tap_frac: [[f32; MAX_TAPS]; 2],
    er_lp: [f32; 2],
    er_a: f32,
    diff: [[Diffuser; 4]; 2],
    diff_len: [f32; 4],
    in_hp: [f32; 2],
    in_hp_a: f32,
    inj_l: [f32; N],
    inj_r: [f32; N],
    out_l: [f32; N],
    out_r: [f32; N],
    // The pitch layer.
    shifter: Shifter,
    pitch_amt: Smooth,
    // Dynamics and the wet path.
    env: f32,
    env_att: f32,
    env_rel: f32,
    duck: Smooth,
    duck_db: f32,
    drive: Smooth,
    in_gain: Smooth,
    early_g: Smooth,
    late_g: Smooth,
    width: Smooth,
    dry_g: Smooth,
    wet_g: Smooth,
    lc: [Biquad; 2],
    hc: [Biquad; 2],
    lc_f: f32,
    hc_f: f32,
    lc_done: f32,
    hc_done: f32,
    // Control state.
    space: usize,
    fade: Smooth,
    /// Wiping the buffers for a new Space: the next index (MAX: not).
    wipe: usize,
    scale: f32,
    log_rt: f32,
    low_mult: f32,
    high_mult: f32,
    freeze: f32,
    left: usize,
    first: bool,
    ratio: f32,
    pitch_on: bool,
    drive_on: bool,
    // Display.
    hop: usize,
    hop_left: usize,
    hop_sum: f32,
    silent_hops: usize,
    hist_pos: usize,
    count: f32,
    pub tail: u32,
}

impl Reverb {
    pub fn new(sr: f32) -> Self {
        let sr = sr.clamp(8000.0, 768_000.0);
        let ms = sr / 1000.0;
        let max_line = TABLE.iter().map(|s| s.line_ms.1).fold(0.0, f32::max);
        let max_mod = TABLE.iter().map(|s| s.mod_ms).fold(0.0, f32::max);
        let lsize =
            (((max_line * spaces::SCALE_MAX + max_mod) * ms) as usize + 16).next_power_of_two();
        let max_ap = TABLE.iter().map(|s| s.ap_ms.1).fold(0.0, f32::max);
        let asize = (((max_ap * spaces::SCALE_MAX) * ms) as usize + 8).next_power_of_two();
        let pre_len = ((MAX_PREDELAY_MS
            + (spaces::longest_tap_ms() * spaces::SCALE_MAX).max(MAX_SWELL_MS))
            * ms) as usize
            + 16;
        let psize = pre_len.next_power_of_two();
        let max_diff = TABLE.iter().map(|s| s.diff_ms[3]).fold(0.0, f32::max);
        let dmax = (max_diff * spaces::SCALE_MAX * ms) as usize + 4;
        let mk = || {
            [
                Diffuser::new(dmax),
                Diffuser::new(dmax),
                Diffuser::new(dmax),
                Diffuser::new(dmax),
            ]
        };
        let mut lfo_c = [0.0; N];
        let mut lfo_s = [0.0; N];
        for i in 0..N {
            let a = i as f32 * 2.399_963; // golden angle: spread start phases
            lfo_c[i] = a.cos();
            lfo_s[i] = a.sin();
        }
        let hop = (HOP_SECONDS * sr) as usize;
        let mut r = Reverb {
            sr,
            tank: vec![0.0; (lsize + STRIDE_PAD) * N],
            lsize,
            lstride: lsize + STRIDE_PAD,
            astride: asize + STRIDE_PAD,
            lmask: lsize - 1,
            apbuf: vec![0.0; (asize + STRIDE_PAD) * N],
            asize,
            amask: asize - 1,
            w: 0,
            len: [0.0; N],
            len_inc: [0.0; N],
            aplen: [0.0; N],
            aplen_inc: [0.0; N],
            interp: [0.0; N],
            band_lo: [0.0; N],
            band_mid: [0.0; N],
            g_lo: [0.0; N],
            g_mid: [0.0; N],
            g_hi: [0.0; N],
            a_lo: 0.0,
            a_hi: 0.0,
            lfo_c,
            lfo_s,
            drift: [0.0; N],
            rot: [(1.0, 0.0); N],
            noise: Noise::new(0x5eed_1234),
            depth: Smooth::new(0.0),
            pre: [vec![0.0; psize], vec![0.0; psize]],
            pmask: psize - 1,
            pre_d: Smooth::new(0.0),
            swell_t: Smooth::new(0.0),
            swell_g: Smooth::new(0.0),
            swell_norm: 1.0,
            sw_a: 0.0,
            sw_b: 0.0,
            sw_x: 0.0,
            sw_step: 1.0 / (SWELL_FADE_MS * 0.001 * sr).max(1.0),
            sw_target: 0.0,
            taps: [Taps::default(); 2],
            tap_pos: [[0.0; MAX_TAPS]; 2],
            tap_int: [[0; MAX_TAPS]; 2],
            tap_frac: [[0.0; MAX_TAPS]; 2],
            er_lp: [0.0; 2],
            er_a: 1.0,
            diff: [mk(), mk()],
            diff_len: [1.0; 4],
            in_hp: [0.0; 2],
            in_hp_a: 1.0 - (-std::f32::consts::TAU * 18.0 / sr).exp(),
            inj_l: pattern(6),
            inj_r: pattern(9),
            out_l: pattern(5),
            out_r: pattern(10),
            shifter: Shifter::new(sr),
            pitch_amt: Smooth::new(0.0),
            env: 0.0,
            env_att: 1.0 - (-1.0 / (0.004 * sr)).exp(),
            env_rel: 1.0 - (-1.0 / (0.12 * sr)).exp(),
            duck: Smooth::new(1.0),
            duck_db: 0.0,
            drive: Smooth::new(1.0),
            in_gain: Smooth::new(1.0),
            early_g: Smooth::new(0.0),
            late_g: Smooth::new(0.0),
            width: Smooth::new(1.0),
            dry_g: Smooth::new(1.0),
            wet_g: Smooth::new(0.0),
            lc: [Biquad::default(); 2],
            hc: [Biquad::default(); 2],
            lc_f: 60.0,
            hc_f: 12000.0,
            lc_done: 0.0,
            hc_done: 0.0,
            space: usize::MAX,
            fade: Smooth::new(1.0),
            wipe: usize::MAX,
            scale: 1.0,
            log_rt: 2.5f32.ln(),
            low_mult: 1.0,
            high_mult: 1.0,
            freeze: 0.0,
            left: 0,
            first: true,
            ratio: 1.0,
            pitch_on: false,
            drive_on: false,
            hop,
            hop_left: hop,
            hop_sum: 0.0,
            silent_hops: HIST,
            hist_pos: 0,
            count: 0.0,
            tail: 0,
        };
        r.set_space(3);
        r
    }

    pub fn reset(&mut self) {
        self.clear();
        self.wipe = usize::MAX;
        self.env = 0.0;
        self.first = true;
        self.left = 0;
    }

    /// `reset` and the input's pre-delay too: nothing of what played is
    /// left (an instrument's all sound off). Allocation-free.
    pub fn silence(&mut self) {
        self.reset();
        for p in self.pre.iter_mut() {
            p.fill(0.0);
        }
        self.in_hp = [0.0; 2];
    }

    fn clear(&mut self) {
        self.tank.fill(0.0);
        self.apbuf.fill(0.0);
        self.clear_small();
    }

    /// Everything but the two large buffers (those a Space change wipes a
    /// slice at a time, see `wipe`).
    fn clear_small(&mut self) {
        self.interp = [0.0; N];
        self.band_lo = [0.0; N];
        self.band_mid = [0.0; N];
        for side in self.diff.iter_mut() {
            for d in side.iter_mut() {
                d.clear();
            }
        }
        self.er_lp = [0.0; 2];
        self.shifter.clear();
        for b in self.lc.iter_mut().chain(self.hc.iter_mut()) {
            b.reset();
        }
    }

    fn space_ref(&self) -> &'static Space {
        &TABLE[self.space.min(TABLE.len() - 1)]
    }

    /// Switch spaces at once (the wet sound is faded out around it).
    fn set_space(&mut self, s: usize) {
        let s = s.min(TABLE.len() - 1);
        if s == self.space {
            return;
        }
        self.space = s;
        let sp = &TABLE[s];
        // The tank and the allpasses are clean here: new, reset or wiped.
        self.clear_small();
        self.taps = [spaces::taps(sp, 0), spaces::taps(sp, 1)];
        self.a_lo = 1.0 - (-std::f32::consts::TAU * sp.low_hz / self.sr).exp();
        self.a_hi = 1.0 - (-std::f32::consts::TAU * sp.high_hz / self.sr).exp();
        self.er_a = 1.0 - (-std::f32::consts::TAU * sp.er_lp_hz / self.sr).exp();
        self.place_lines(true);
    }

    /// Line lengths for the current scale; `jump` sets them at once.
    fn place_lines(&mut self, jump: bool) {
        let sp = self.space_ref();
        let ms = self.sr / 1000.0;
        let maxl = (self.lsize - 8) as f32;
        let maxa = (self.asize - 4) as f32;
        for i in 0..N {
            let l = (spaces::spread(sp.line_ms, spaces::LINE_SPREAD[i]) * self.scale * ms)
                .clamp(4.0, maxl - sp.mod_ms * ms - 4.0);
            let a = (spaces::spread(sp.ap_ms, spaces::AP_SPREAD[i]) * self.scale * ms)
                .round()
                .clamp(2.0, maxa);
            if jump {
                self.len[i] = l;
                self.len_inc[i] = 0.0;
                self.aplen[i] = a;
                self.aplen_inc[i] = 0.0;
            } else {
                self.len_inc[i] = (l - self.len[i]) / TICK as f32;
                // The allpass glides to a whole number of samples and then
                // stays there (no interpolation loss in a frozen tank).
                let d = a - self.aplen[i];
                let step = if d.abs() < 0.01 { d } else { d * 0.25 };
                self.aplen_inc[i] = step / TICK as f32;
            }
        }
        let ms = self.sr / 1000.0;
        for (j, d) in self.diff_len.iter_mut().enumerate() {
            *d = (sp.diff_ms[j] * self.scale * ms).max(1.0);
        }
    }

    /// Per-tick control: smoothing, coefficients, the space switch.
    fn control(&mut self, v: &[f32]) {
        let sr = self.sr;
        let tick_s = TICK as f32 / sr;
        let k = |tau: f32| 1.0 - (-tick_s / tau).exp();
        let first = self.first;
        self.first = false;
        let kk = |tau: f32| if first { 1.0 } else { k(tau) };

        // Space: fade the wet sound out, switch, fade back in.
        let want = (v[SPACE] as usize).min(TABLE.len() - 1);
        if first {
            self.set_space(want);
        }
        if want != self.space && self.fade.v <= 1e-4 && self.wipe == usize::MAX {
            self.wipe = 0;
        }
        if self.wipe != usize::MAX {
            // The old space's buffers are wiped over about 40 ms while the
            // wet sound is out and nothing is written into them, instead of
            // megabytes in one tick (a CPU spike on a Space change).
            let (nt, na) = (self.tank.len(), self.apbuf.len());
            let per = ((nt + na) as f32 * TICK as f32 / (0.04 * sr)) as usize + 1;
            let end = (self.wipe + per).min(nt + na);
            let (a, b) = (self.wipe, end);
            if a < nt {
                self.tank[a..b.min(nt)].fill(0.0);
            }
            if b > nt {
                self.apbuf[a.max(nt) - nt..b - nt].fill(0.0);
            }
            self.wipe = end;
            if end >= nt + na {
                self.wipe = usize::MAX;
                self.set_space(want);
            }
        }
        let fade_step = TICK as f32 / (0.03 * sr);
        let target = if want == self.space {
            (self.fade.v + fade_step).min(1.0)
        } else {
            (self.fade.v - fade_step).max(0.0)
        };
        self.fade.inc = (target - self.fade.v) / TICK as f32;
        let sp = self.space_ref();

        // Size glides (the lines slide in pitch like a real change of room).
        let st = spaces::size_scale(v[SIZE]);
        self.scale += (st - self.scale) * kk(0.12);
        if (st - self.scale).abs() < 1e-5 {
            self.scale = st;
        }
        self.place_lines(first);

        // Decay per band.
        self.log_rt += ((v[DECAY] / 1000.0).max(0.05).ln() - self.log_rt) * kk(0.08);
        self.low_mult += (v[LOW_DECAY] / 100.0 - self.low_mult) * kk(0.08);
        self.high_mult += (v[HIGH_DECAY] / 100.0 - self.high_mult) * kk(0.08);
        let fz_t = if v[FREEZE] >= 0.5 { 1.0 } else { 0.0 };
        self.freeze += (fz_t - self.freeze) * kk(0.02);
        if (fz_t - self.freeze).abs() < 1e-4 {
            self.freeze = fz_t;
        }
        let rt = self.log_rt.exp();
        let rts = [
            (rt * self.low_mult).max(0.05),
            rt.max(0.05),
            (rt * self.high_mult).max(0.05),
        ];
        let ms = sr / 1000.0;
        let depth_t = sp.mod_ms * ms * (v[MODULATION] / 100.0) * self.scale.sqrt();
        if first {
            self.depth.jump(depth_t);
        } else {
            self.depth.aim(depth_t, k(0.1));
        }
        let fz = self.freeze;
        let ln1000 = 6.907_755;
        for i in 0..N {
            let loop_len = self.len[i] + self.aplen[i] + 0.5 * self.depth.v;
            let e = -ln1000 * loop_len / sr;
            let g = |rt: f32| {
                let g = (e / rt).exp();
                g + fz * (FREEZE_GAIN - g).max(0.0)
            };
            self.g_lo[i] = g(rts[0]);
            self.g_mid[i] = g(rts[1]);
            self.g_hi[i] = g(rts[2]);
        }

        // Modulation rates drift slowly at random.
        let kd = k(0.7);
        for i in 0..N {
            self.drift[i] += (self.noise.next() * 1.7 - self.drift[i]) * kd;
            let hz = sp.mod_hz * RATE_SPREAD[i] * (1.0 + 0.35 * self.drift[i]);
            let w = std::f32::consts::TAU * hz / sr;
            let (s, c) = w.sin_cos();
            // Rotate one tick at once, keep the phasor on the unit circle.
            let (mut pc, mut ps) = (self.lfo_c[i], self.lfo_s[i]);
            let norm = 1.5 - 0.5 * (pc * pc + ps * ps);
            pc *= norm;
            ps *= norm;
            self.lfo_c[i] = pc;
            self.lfo_s[i] = ps;
            self.rot[i] = (c, s);
        }

        // Pre-delay and the early reflection taps.
        let pre_t = (v[PREDELAY].clamp(0.0, MAX_PREDELAY_MS) * ms).max(0.0);
        if first {
            self.pre_d.jump(pre_t);
        } else {
            self.pre_d.aim(pre_t, k(0.08));
        }
        let pd_end = self.pre_d.v + self.pre_d.inc * TICK as f32;

        // Swell: the input reaches the tank through taps spread over the
        // swell time with rising gains, so the tail builds up instead of
        // starting at once. Close taps add up in phase, far ones in power.
        let sw_ms = v
            .get(SWELL)
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, MAX_SWELL_MS);
        self.sw_target = sw_ms * ms;
        if first {
            self.swell_t.jump(sw_ms * ms);
            self.sw_a = self.sw_target;
            self.sw_x = 0.0;
        } else {
            self.swell_t.aim(sw_ms * ms, k(0.08));
        }
        let sw_now = self.swell_t.v / ms;
        self.swell_g.aim((sw_now / 15.0).clamp(0.0, 1.0), kk(0.02));
        let coherent = (sw_now / 60.0).clamp(0.0, 1.0);
        let (mut sum, mut pow) = (0.0f32, 0.0f32);
        for kx in 0..SWELL_TAPS {
            let w = (kx + 1) as f32;
            sum += w;
            pow += w * w;
        }
        self.swell_norm = 1.0 / (sum + (pow.sqrt() - sum) * coherent);
        let tscale = self.scale * ms;
        for ch in 0..2 {
            let t = &self.taps[ch];
            for kx in 0..t.n {
                let d = pd_end + t.ms[kx] * tscale;
                self.tap_pos[ch][kx] = d;
                let di = d as usize;
                self.tap_int[ch][kx] = di;
                self.tap_frac[ch][kx] = d - di as f32;
            }
        }

        // Levels.
        let in_t = 1.0 - fz;
        let early_t = db_to_gain(sp.early_db) * (v[EARLY] / 50.0) * 0.28;
        // Long tails hold more energy: lift them less than physics would.
        // Drive holds the tank level down: make some of it up.
        let makeup = 1.0 + 0.7 * v[DRIVE] / 100.0;
        let late_t = db_to_gain(sp.late_db) * 0.55 * (rt.max(0.3) / 2.0).powf(-0.28) * makeup;
        let mix = v[MIX] / 100.0;
        let (ws, wc) = (mix * std::f32::consts::FRAC_PI_2).sin_cos();
        let out = db_to_gain(v[OUTPUT]);
        let fade_end = self.fade.v + self.fade.inc * TICK as f32;
        let ks = kk(0.02);
        self.in_gain.aim(in_t, ks);
        self.early_g.aim(early_t * fade_end, ks);
        self.late_g.aim(late_t * fade_end, ks);
        self.width.aim(v[WIDTH] / 100.0, ks);
        self.dry_g.aim(wc * out, ks);
        self.wet_g.aim(ws * out, ks);

        // Ducking: 0 dB below -36 dBFS, the full depth from -12 dBFS.
        let env_db = gain_to_db(self.env);
        let depth_db = 24.0 * v[DUCKING] / 100.0;
        let amount = ((env_db + 36.0) / 24.0).clamp(0.0, 1.0);
        self.duck_db = depth_db * amount;
        self.duck
            .aim(db_to_gain(-self.duck_db), if first { 1.0 } else { 0.5 });

        // Drive inside the tank.
        let d = v[DRIVE] / 100.0;
        self.drive.aim(1.0 + 15.0 * d * d, kk(0.03));
        self.drive_on = d > 0.0 || self.drive.v > 1.0001;

        // The pitch layer.
        let pidx = v[PITCH] as usize;
        let amt_t = if pidx == 0 {
            0.0
        } else {
            0.75 * v[PITCH_AMOUNT] / 100.0
        };
        if pidx != 0 {
            self.ratio = [1.0, 0.5, 2.0, 1.498_307][pidx.min(3)];
        }
        self.pitch_amt.aim(amt_t, kk(0.03));
        self.pitch_on = amt_t > 0.0 || self.pitch_amt.v > 1e-5;
        if !self.pitch_on {
            self.pitch_amt.jump(0.0);
        }

        // Wet filters (designed when they moved noticeably).
        let lc_t = v[LOW_CUT].clamp(20.0, 1000.0);
        let hc_t = v[HIGH_CUT].clamp(1000.0, 20000.0);
        self.lc_f = (self.lc_f.ln() + (lc_t.ln() - self.lc_f.ln()) * kk(0.03)).exp();
        self.hc_f = (self.hc_f.ln() + (hc_t.ln() - self.hc_f.ln()) * kk(0.03)).exp();
        if (self.lc_f / self.lc_done - 1.0).abs() > 0.002 {
            for b in &mut self.lc {
                b.design(Shape::HighPass, sr, self.lc_f, 0.707, 0.0);
            }
            self.lc_done = self.lc_f;
        }
        if (self.hc_f / self.hc_done - 1.0).abs() > 0.002 {
            let f = self.hc_f.min(sr * 0.45);
            for b in &mut self.hc {
                b.design(Shape::LowPass, sr, f, 0.707, 0.0);
            }
            self.hc_done = self.hc_f;
        }

        // The honest tail: -90 dB of the slowest band, plus the way in.
        self.tail = if v[FREEZE] >= 0.5 {
            u32::MAX
        } else {
            let slow = rts[0].max(rts[1]).max(rts[2]).max(v[DECAY] / 1000.0);
            let secs = 1.5 * slow + v[PREDELAY] / 1000.0 + sw_ms / 1000.0 + 0.7;
            (secs * sr).min(u32::MAX as f32 / 2.0) as u32
        };
    }

    /// The ducking applied to the wet sound now (dB, positive).
    pub fn duck_db(&self) -> f32 {
        self.duck_db
    }

    /// Process a stereo block in place.
    pub fn process(&mut self, v: &[f32], shared: Option<&Shared>, l: &mut [f32], r: &mut [f32]) {
        let _guard = crate::dsp::DenormalGuard::new();
        let n = l.len().min(r.len());
        let (lstride, lmask, astride, amask, pmask) = (
            self.lstride,
            self.lmask,
            self.astride,
            self.amask,
            self.pmask,
        );
        for s in 0..n {
            if self.left == 0 {
                self.control(v);
                self.left = TICK;
            }
            self.left -= 1;
            let sp = self.space_ref();
            let w = self.w;
            let xl = if l[s].is_finite() { l[s] } else { 0.0 };
            let xr = if r[s].is_finite() { r[s] } else { 0.0 };

            // The level that ducks the tail.
            let e = xl.abs().max(xr.abs());
            let c = if e > self.env {
                self.env_att
            } else {
                self.env_rel
            };
            self.env += c * (e - self.env);

            // Rumble out, into the pre-delay.
            self.in_hp[0] += self.in_hp_a * (xl - self.in_hp[0]);
            self.in_hp[1] += self.in_hp_a * (xr - self.in_hp[1]);
            self.pre[0][w & pmask] = xl - self.in_hp[0];
            self.pre[1][w & pmask] = xr - self.in_hp[1];
            let pd = self.pre_d.next();
            let mut pl = read_lin(&self.pre[0], pmask, w, pd);
            let mut pr = read_lin(&self.pre[1], pmask, w, pd);
            self.swell_t.next();
            let sg = self.swell_g.next();
            if sg > 0.0 || self.swell_g.inc != 0.0 {
                if self.sw_x <= 0.0 && self.sw_target != self.sw_a {
                    self.sw_b = self.sw_target;
                    self.sw_x = self.sw_step;
                }
                let taps = |st: f32| {
                    let step = st / (SWELL_TAPS - 1) as f32;
                    let (mut sl, mut sr) = (0.0f32, 0.0f32);
                    for kx in 0..SWELL_TAPS {
                        let d = pd + step * kx as f32;
                        let g = (kx + 1) as f32;
                        sl += g * read_lin(&self.pre[0], pmask, w, d);
                        sr += g * read_lin(&self.pre[1], pmask, w, d);
                    }
                    (sl, sr)
                };
                let (mut sl, mut sr) = taps(self.sw_a);
                if self.sw_x > 0.0 {
                    let (bl, br) = taps(self.sw_b);
                    let x = self.sw_x;
                    sl += x * (bl - sl);
                    sr += x * (br - sr);
                    self.sw_x += self.sw_step;
                    if self.sw_x >= 1.0 {
                        self.sw_a = self.sw_b;
                        self.sw_x = 0.0;
                    }
                }
                let nrm = self.swell_norm;
                pl += (sl * nrm - pl) * sg;
                pr += (sr * nrm - pr) * sg;
            } else {
                // Swell is off: the taps take the setting at once.
                self.sw_a = self.sw_target;
                self.sw_x = 0.0;
            }

            let ig = self.in_gain.next();
            // Early reflections.
            let mut er = [0.0f32; 2];
            for (ch, out) in er.iter_mut().enumerate() {
                let t = &self.taps[ch];
                let buf = &self.pre[ch][..=pmask];
                let (ti, tf) = (&self.tap_int[ch], &self.tap_frac[ch]);
                let mut acc = 0.0;
                for k in 0..t.n.min(MAX_TAPS) {
                    // `read_lin` with the split made at the tick.
                    let di = ti[k];
                    let a = buf[w.wrapping_sub(di) & pmask];
                    let b = buf[w.wrapping_sub(di + 1) & pmask];
                    acc += t.gain[k] * (a + tf[k] * (b - a));
                }
                self.er_lp[ch] += self.er_a * (acc * ig - self.er_lp[ch]);
                *out = self.er_lp[ch];
            }

            // Input diffusion.
            let g = sp.diff_gain;
            let (mut dl, mut dr) = (pl, pr);
            for j in 0..4 {
                dl = self.diff[0][j].tick(dl, self.diff_len[j], g);
                dr = self.diff[1][j].tick(dr, self.diff_len[j], -g);
            }
            dl *= ig;
            dr *= ig;

            // The tank.
            let depth = self.depth.next();
            let apg = sp.ap_gain;
            let (a_lo, a_hi) = (self.a_lo, self.a_hi);
            // Stage 1 (vectorises): modulation, read positions, the
            // allpass interpolation coefficients.
            let mut eta = [0.0f32; N];
            let mut m = [0usize; N];
            let half = depth * 0.5;
            for i in 0..N {
                let (rc, rs) = self.rot[i];
                let (pc, ps) = (self.lfo_c[i], self.lfo_s[i]);
                self.lfo_c[i] = pc * rc - ps * rs;
                self.lfo_s[i] = pc * rs + ps * rc;
                self.len[i] += self.len_inc[i];
                self.aplen[i] += self.aplen_inc[i];
                let d = self.len[i] + half * (1.0 + ps);
                let fl = (d - 0.5).floor();
                let frac = d - fl;
                eta[i] = (1.0 - frac) / (1.0 + frac);
                m[i] = fl as usize;
            }
            // Stage 2: read the lines (allpass interpolation, lossless at
            // every fraction) and run the allpass inside each line.
            let mut z = [0.0f32; N];
            for i in 0..N {
                let line = &self.tank[i * lstride..][..=lmask];
                let x0 = line[w.wrapping_sub(m[i]) & lmask];
                let x1 = line[w.wrapping_sub(m[i] + 1) & lmask];
                let y = eta[i] * (x0 - self.interp[i]) + x1;
                self.interp[i] = y;
                let ab = &mut self.apbuf[i * astride..][..=amask];
                let dv = read_lin(ab, amask, w, self.aplen[i]);
                let vv = y + apg * dv;
                ab[w & amask] = if self.wipe == usize::MAX { vv } else { 0.0 };
                z[i] = dv - apg * vv;
            }
            // Stage 3 (vectorises): three-band decay.
            for i in 0..N {
                let y = z[i];
                self.band_lo[i] += a_lo * (y - self.band_lo[i]);
                let rest = y - self.band_lo[i];
                self.band_mid[i] += a_hi * (rest - self.band_mid[i]);
                let hi = rest - self.band_mid[i];
                z[i] = self.g_lo[i] * self.band_lo[i]
                    + self.g_mid[i] * self.band_mid[i]
                    + self.g_hi[i] * hi;
            }
            let kd = self.drive.next();
            if self.drive_on {
                let inv = 1.0 / kd;
                for v in z.iter_mut() {
                    *v = soft(*v * kd) * inv;
                }
            }
            let mut late = [0.0f32; 2];
            for i in 0..N {
                late[0] += self.out_l[i] * z[i];
                late[1] += self.out_r[i] * z[i];
            }
            let pa = self.pitch_amt.next();
            if self.pitch_on {
                let mut p = 0.0;
                for i in 0..N {
                    p += PICKUP[i] * z[i];
                }
                let sh = self.shifter.tick(p, self.ratio);
                let delta = pa * (sh - p);
                for i in 0..N {
                    z[i] += PICKUP[i] * delta;
                }
            }
            fwht16(&mut z);
            let open = if self.wipe == usize::MAX { 1.0 } else { 0.0 };
            for i in 0..N {
                let x = z[i] + dl * self.inj_l[i] + dr * self.inj_r[i];
                self.tank[i * lstride + (w & lmask)] = open * x.clamp(-48.0, 48.0);
            }

            // The wet sound.
            self.fade.next();
            let (eg, lg) = (self.early_g.next(), self.late_g.next());
            let duck = self.duck.next();
            let mut wl = (late[0] * lg + er[0] * eg) * duck;
            let mut wr = (late[1] * lg + er[1] * eg) * duck;
            wl = self.hc[0].tick(self.lc[0].tick(wl));
            wr = self.hc[1].tick(self.lc[1].tick(wr));
            let mid = 0.5 * (wl + wr);
            let side = 0.5 * (wl - wr) * self.width.next();
            wl = mid + side;
            wr = mid - side;
            self.hop_sum += wl * wl + wr * wr;
            let (dry, wet) = (self.dry_g.next(), self.wet_g.next());
            l[s] = xl * dry + wl * wet;
            r[s] = xr * dry + wr * wet;
            self.w = w.wrapping_add(1);

            self.hop_left -= 1;
            if self.hop_left == 0 {
                self.hop_left = self.hop;
                self.push_history(shared);
            }
        }
    }

    /// One slot of the wet level history for the display.
    fn push_history(&mut self, shared: Option<&Shared>) {
        let rms = (self.hop_sum / (2 * self.hop) as f32).sqrt();
        self.hop_sum = 0.0;
        let db = gain_to_db(rms);
        if db < -96.0 {
            self.silent_hops = self.silent_hops.saturating_add(1);
        } else {
            self.silent_hops = 0;
        }
        let Some(sh) = shared else { return };
        if sh.scope.len() < SCOPE_LEN {
            return;
        }
        if self.silent_hops <= HIST {
            let pos = self.hist_pos;
            sh.scope[pos].set(((db + 72.0) / 72.0).clamp(0.0, 1.0));
            self.hist_pos = (pos + 1) % HIST;
            self.count = (self.count + 1.0) % (HIST as f32 * 10_000.0);
            sh.scope[SCOPE_COUNT].set(self.count);
        }
        sh.scope[SCOPE_DUCK].set(self.duck_db);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The cost test times alone: the other tests that run audio hold this
    /// for reading, the cost test for writing.
    pub(crate) static TIMING: std::sync::RwLock<()> = std::sync::RwLock::new(());

    pub(crate) fn sharing() -> std::sync::RwLockReadGuard<'static, ()> {
        TIMING.read().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn a_space_change_wipes_the_tank_over_many_ticks() {
        // The audit found the whole tank (2.3 MB at 48 kHz) cleared in
        // one control tick: a CPU spike. It is now wiped a slice per tick
        // while the wet sound is out, and the new space starts clean.
        let _g = sharing();
        let sr = 48000.0;
        let mut r = Reverb::new(sr);
        let mut v = values(|_| {});
        let noise: Vec<f32> = (0..48000)
            .map(|i| ((i * 7919 % 997) as f32 / 498.0 - 1.0) * 0.3)
            .collect();
        let (mut a, mut b) = (noise.clone(), noise.clone());
        r.process(&v, None, &mut a, &mut b);
        v[SPACE] = ((v[SPACE] as usize + 3) % TABLE.len()) as f32;
        let mut ticks_wiping = 0;
        let mut blocks = 0;
        while blocks < 400 {
            let (mut a, mut b) = (vec![0.0f32; TICK], vec![0.0f32; TICK]);
            r.process(&v, None, &mut a, &mut b);
            if r.wipe != usize::MAX {
                ticks_wiping += 1;
            }
            assert!(a.iter().chain(&b).all(|x| x.is_finite()));
            blocks += 1;
        }
        assert_eq!(r.space, v[SPACE] as usize);
        // About 40 ms of 32-sample ticks (60), never one tick.
        assert!((20..100).contains(&ticks_wiping), "{ticks_wiping}");
    }

    fn values(f: impl Fn(&mut Vec<f32>)) -> Vec<f32> {
        let mut v = defaults();
        v[MIX] = 100.0;
        f(&mut v);
        v
    }

    fn run(rv: &mut Reverb, v: &[f32], l: &mut [f32], r: &mut [f32]) {
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            rv.process(v, None, a, b);
        }
    }

    fn noise(n: usize, seed: u32, amp: f32) -> Vec<f32> {
        let mut g = Noise::new(seed);
        (0..n).map(|_| amp * g.next()).collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn db(x: f32) -> f32 {
        20.0 * x.max(1e-12).log10()
    }

    /// The impulse response of both channels summed.
    fn impulse(v: &[f32], sr: f32, secs: f32) -> Vec<f32> {
        let mut rv = Reverb::new(sr);
        let n = (secs * sr) as usize;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0;
        r[0] = 1.0;
        run(&mut rv, v, &mut l, &mut r);
        l.iter().zip(&r).map(|(a, b)| a + b).collect()
    }

    /// RT60 from the Schroeder energy decay curve, fitted from -5 to -35 dB.
    fn rt60(ir: &[f32], sr: f32) -> f32 {
        let mut edc = vec![0.0f64; ir.len()];
        let mut acc = 0.0f64;
        for i in (0..ir.len()).rev() {
            acc += (ir[i] as f64).powi(2);
            edc[i] = acc;
        }
        let total = edc[0];
        let at = |level_db: f64| {
            edc.iter()
                .position(|&e| 10.0 * (e / total).log10() < level_db)
                .unwrap_or(ir.len()) as f32
                / sr
        };
        let (t5, t35) = (at(-5.0), at(-35.0));
        (t35 - t5) * 2.0
    }

    #[test]
    fn silence_in_gives_silence_out() {
        let _shared = sharing();
        for s in 0..TABLE.len() {
            let v = values(|v| {
                v[SPACE] = s as f32;
                v[PITCH] = 2.0;
                v[DRIVE] = 50.0;
                v[MODULATION] = 100.0;
            });
            let mut rv = Reverb::new(48000.0);
            let mut l = vec![0.0; 48000];
            let mut r = vec![0.0; 48000];
            run(&mut rv, &v, &mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| *x == 0.0), "{}", TABLE[s].name);
        }
    }

    #[test]
    fn the_decay_matches_the_decay_knob() {
        let _shared = sharing();
        let mut bad = Vec::new();
        for (space, decay) in [(0usize, 0.8f32), (3, 2.5), (4, 6.0), (5, 4.0), (6, 12.0)] {
            for sr in [48000.0, 96000.0] {
                let v = values(|v| {
                    v[SPACE] = space as f32;
                    v[DECAY] = decay * 1000.0;
                    v[LOW_DECAY] = 100.0;
                    v[HIGH_DECAY] = 100.0;
                    v[EARLY] = 0.0;
                    v[LOW_CUT] = 20.0;
                    v[HIGH_CUT] = 20000.0;
                });
                let ir = impulse(&v, sr, decay * 2.0 + 1.0);
                let rt = rt60(&ir, sr);
                eprintln!(
                    "{} {sr}: decay {decay} s, measured {rt:.2} s",
                    TABLE[space].name
                );
                if (rt / decay - 1.0).abs() > 0.2 {
                    bad.push((TABLE[space].name, sr, decay, rt));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// Kurtosis of the impulse response in windows: a dense, smooth tail
    /// is close to Gaussian (3); sparse echoes or grain push it up.
    #[test]
    fn the_tail_is_dense_in_every_space() {
        let _shared = sharing();
        let sr = 48000.0;
        let mut worst = Vec::new();
        for s in 0..TABLE.len() {
            let v = values(|v| {
                v[SPACE] = s as f32;
                v[DECAY] = 8.0 * 1000.0;
                v[EARLY] = 0.0;
                v[PREDELAY] = 0.0;
            });
            let ir = impulse(&v, sr, 2.0);
            let win = (0.05 * sr) as usize;
            let from = (spaces::spread(TABLE[s].line_ms, 1.0) * 1.25 * sr / 1000.0) as usize;
            let mut ks = Vec::new();
            let mut at = from;
            while at + win <= ir.len() {
                let x = &ir[at..at + win];
                let m2 = x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / win as f64;
                let m4 = x.iter().map(|v| (*v as f64).powi(4)).sum::<f64>() / win as f64;
                ks.push((m4 / (m2 * m2)) as f32);
                at += win;
            }
            let k = ks.iter().cloned().fold(0.0, f32::max);
            eprintln!(
                "{}: kurtosis from {:.0} ms worst {k:.2} {ks:.1?}",
                TABLE[s].name,
                from as f32 / 48.0
            );
            worst.push(k);
        }
        assert!(worst.iter().all(|k| *k < 4.5), "{worst:?}");
    }

    /// No metallic ringing: averaged over the tail, no narrow band stands
    /// far above its neighbours.
    #[test]
    fn the_tail_does_not_ring() {
        let _shared = sharing();
        use crate::dsp::fft::{hann, Complex, Fft};
        let sr = 48000.0;
        let n = 4096;
        let fft = Fft::new(n);
        let win = hann(n);
        let mut worst = Vec::new();
        for s in 0..TABLE.len() {
            let v = values(|v| {
                v[SPACE] = s as f32;
                v[DECAY] = 4.0 * 1000.0;
                v[HIGH_DECAY] = 100.0;
                v[LOW_DECAY] = 100.0;
                v[EARLY] = 0.0;
            });
            let ir = impulse(&v, sr, 3.0);
            let mut power = vec![0.0f64; n / 2];
            let segs = 16;
            for k in 0..segs {
                let at = (0.5 * sr) as usize + k * n / 2;
                // Undo the decay so every segment counts the same.
                let e: f32 = ir[at..at + n].iter().map(|x| x * x).sum();
                let g = 1.0 / e.sqrt().max(1e-12);
                let mut buf: Vec<Complex> = (0..n)
                    .map(|i| Complex::new(ir[at + i] * win[i] * g, 0.0))
                    .collect();
                fft.forward(&mut buf);
                for (p, c) in power.iter_mut().zip(&buf) {
                    *p += c.norm_sqr() as f64;
                }
            }
            let bin = sr / n as f32;
            let (b0, b1) = ((150.0 / bin) as usize, (8000.0 / bin) as usize);
            let mut peak = 0.0f32;
            for b in b0..b1 {
                // Compare with the average over a third of an octave.
                let half = ((b as f32 * 0.12) as usize).max(4);
                let around = &power[b - half..b + half];
                let mean = around.iter().sum::<f64>() / around.len() as f64;
                peak = peak.max(10.0 * (power[b] / mean).log10() as f32);
            }
            eprintln!("{}: strongest narrow peak {peak:.1} dB", TABLE[s].name);
            worst.push(peak);
        }
        assert!(worst.iter().all(|p| *p < 8.0), "{worst:?}");
    }

    fn goertzel_db(x: &[f32], sr: f32, hz: f32) -> f32 {
        let w = std::f32::consts::TAU * hz / sr;
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for &s in x {
            let s0 = s + 2.0 * w.cos() * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        db((s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2)
            .max(0.0)
            .sqrt()
            / x.len() as f32)
    }

    #[test]
    fn drive_saturates_the_tank() {
        let _shared = sharing();
        // A 200 Hz tone at -12 dBFS: drive adds the third harmonic.
        let third = |drive: f32| {
            let v = values(|v| {
                v[DRIVE] = drive;
                v[DECAY] = 4.0 * 1000.0;
            });
            let sr = 48000.0;
            let mut rv = Reverb::new(sr);
            let tone: Vec<f32> = (0..96000)
                .map(|i| 0.25 * (std::f32::consts::TAU * 200.0 * i as f32 / sr).sin())
                .collect();
            let (mut l, mut r) = (tone.clone(), tone);
            run(&mut rv, &v, &mut l, &mut r);
            let x = &l[48000..];
            (
                goertzel_db(x, sr, 600.0) - goertzel_db(x, sr, 200.0),
                db(rms(x)),
            )
        };
        let (clean, clean_level) = third(0.0);
        let (driven, driven_level) = third(65.0);
        eprintln!(
            "drive 65 %: third harmonic {clean:.1} -> {driven:.1} dB, level {:.1} dB",
            driven_level - clean_level
        );
        assert!(driven - clean > 20.0);
        assert!((driven_level - clean_level).abs() < 6.0);
    }

    #[test]
    fn low_and_high_decay_shape_the_tail() {
        let _shared = sharing();
        // A long low decay keeps the bass, a short high decay darkens it.
        let ir_for = |lo: f32, hi: f32| {
            let v = values(|v| {
                v[DECAY] = 3.0 * 1000.0;
                v[LOW_DECAY] = lo;
                v[HIGH_DECAY] = hi;
                v[EARLY] = 0.0;
                v[LOW_CUT] = 20.0;
                v[HIGH_CUT] = 20000.0;
            });
            impulse(&v, 48000.0, 4.0)
        };
        let band = |ir: &[f32], lp: bool| {
            // Energy of the late tail (2..3 s) below 150 Hz or above 5 kHz.
            let mut b = Biquad::default();
            let shape = if lp { Shape::LowPass } else { Shape::HighPass };
            b.design(shape, 48000.0, if lp { 150.0 } else { 5000.0 }, 0.707, 0.0);
            let y: Vec<f32> = ir.iter().map(|x| b.tick(*x)).collect();
            rms(&y[96000..144000])
        };
        let flat = ir_for(100.0, 100.0);
        let dark = ir_for(250.0, 30.0);
        assert!(db(band(&dark, true)) - db(band(&flat, true)) > 6.0);
        assert!(db(band(&flat, false)) - db(band(&dark, false)) > 20.0);
    }

    #[test]
    fn extreme_settings_stay_finite_at_every_rate() {
        let _shared = sharing();
        for sr in [44100.0, 48000.0, 88200.0, 96000.0, 176400.0, 192000.0] {
            for s in 0..TABLE.len() {
                for pitch in 0..4 {
                    let v = values(|v| {
                        v[SPACE] = s as f32;
                        v[DECAY] = 60.0 * 1000.0;
                        v[SIZE] = 100.0;
                        v[PREDELAY] = 500.0;
                        v[LOW_DECAY] = 300.0;
                        v[HIGH_DECAY] = 150.0;
                        v[MODULATION] = 100.0;
                        v[PITCH] = pitch as f32;
                        v[PITCH_AMOUNT] = 100.0;
                        v[DRIVE] = if pitch % 2 == 0 { 100.0 } else { 0.0 };
                        v[WIDTH] = 150.0;
                        v[OUTPUT] = 18.0;
                    });
                    let mut rv = Reverb::new(sr);
                    let n = (sr * 1.5) as usize;
                    let mut l = noise(n, 3, 1.0);
                    let mut r = noise(n, 4, 1.0);
                    run(&mut rv, &v, &mut l, &mut r);
                    let mut peak = 0.0f32;
                    for x in l.iter().chain(&r) {
                        assert!(x.is_finite());
                        peak = peak.max(x.abs());
                    }
                    // Then silence: the tail must not grow.
                    let mut l2 = vec![0.0; n];
                    let mut r2 = vec![0.0; n];
                    run(&mut rv, &v, &mut l2, &mut r2);
                    let tail = rms(&l2[n / 2..]);
                    assert!(l2.iter().all(|x| x.is_finite()));
                    assert!(
                        peak < 60.0 && tail < 8.0,
                        "{} pitch {pitch} at {sr}: peak {peak}, tail {tail}",
                        TABLE[s].name
                    );
                }
            }
        }
    }

    #[test]
    fn freeze_holds_the_tail_and_mutes_the_input() {
        let _shared = sharing();
        for s in [0usize, 3, 6] {
            let sr = 48000.0;
            let mut rv = Reverb::new(sr);
            let v = values(|v| {
                v[SPACE] = s as f32;
                v[DECAY] = 1.0 * 1000.0;
            });
            let mut l = noise(48000, 5, 0.3);
            let mut r = noise(48000, 6, 0.3);
            run(&mut rv, &v, &mut l, &mut r);
            let frozen = values(|v| {
                v[SPACE] = s as f32;
                v[DECAY] = 1.0 * 1000.0;
                v[FREEZE] = 1.0;
            });
            // Keep playing into it: the frozen sound must not take it in.
            let secs = 12;
            let mut levels = Vec::new();
            for k in 0..secs {
                let amp = if k < 3 { 0.5 } else { 0.0 };
                let mut l = noise(48000, 7 + k, amp);
                let mut r = noise(48000, 8 + k, amp);
                run(&mut rv, &frozen, &mut l, &mut r);
                levels.push(db(rms(&l)));
            }
            eprintln!("{} frozen: {levels:.1?}", TABLE[s].name);
            let a = levels[1];
            let b = levels[secs as usize - 1];
            assert!(a > -40.0, "{}: something is held", TABLE[s].name);
            assert!((a - b).abs() < 1.5, "{}: {a} dB then {b} dB", TABLE[s].name);
            assert_eq!(rv.tail, u32::MAX);
        }
    }

    #[test]
    fn ducking_lowers_the_wet_sound_while_the_input_plays() {
        let _shared = sharing();
        let wet_level = |duck: f32| {
            let v = values(|v| {
                v[DUCKING] = duck;
                v[DECAY] = 3.0 * 1000.0;
            });
            let mut rv = Reverb::new(48000.0);
            let mut l = noise(96000, 9, 0.5);
            let mut r = noise(96000, 10, 0.5);
            run(&mut rv, &v, &mut l, &mut r);
            let during = rms(&l[48000..]);
            let mut l2 = vec![0.0; 48000];
            let mut r2 = vec![0.0; 48000];
            run(&mut rv, &v, &mut l2, &mut r2);
            (during, rms(&l2[24000..36000]), rv.duck_db())
        };
        let (open, open_tail, _) = wet_level(0.0);
        let (ducked, ducked_tail, gr) = wet_level(100.0);
        eprintln!(
            "ducking: {:.1} dB while playing, tail {:.1} dB",
            db(ducked) - db(open),
            db(ducked_tail) - db(open_tail)
        );
        assert!(db(open) - db(ducked) > 15.0);
        // Once the input stops the tail comes back.
        assert!(db(open_tail) - db(ducked_tail) < 3.0);
        assert!(gr < 1.0);
    }

    #[test]
    fn the_pitch_layer_adds_the_octave() {
        let _shared = sharing();
        // A 300 Hz tone into a long tail: energy appears at 600 Hz or 150 Hz.
        let level_at = |pitch: f32, hz: f32| {
            let v = values(|v| {
                v[DECAY] = 6.0 * 1000.0;
                v[PITCH] = pitch;
                v[PITCH_AMOUNT] = 60.0;
                v[HIGH_DECAY] = 100.0;
                v[LOW_CUT] = 20.0;
            });
            let sr = 48000.0;
            let mut rv = Reverb::new(sr);
            let n = 96000;
            let tone: Vec<f32> = (0..n)
                .map(|i| 0.3 * (std::f32::consts::TAU * 300.0 * i as f32 / sr).sin())
                .collect();
            let (mut l, mut r) = (tone.clone(), tone);
            run(&mut rv, &v, &mut l, &mut r);
            // Goertzel over the last second.
            let x = &l[48000..];
            let w = std::f32::consts::TAU * hz / sr;
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for &s in x {
                let s0 = s + 2.0 * w.cos() * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            db((s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2).sqrt() / x.len() as f32)
        };
        let up = level_at(2.0, 600.0) - level_at(0.0, 600.0);
        let down = level_at(1.0, 150.0) - level_at(0.0, 150.0);
        let fifth = level_at(3.0, 450.0) - level_at(0.0, 450.0);
        eprintln!("pitch layer: +1 oct {up:.1} dB, -1 oct {down:.1} dB, +5th {fifth:.1} dB");
        assert!(up > 15.0 && down > 15.0 && fifth > 15.0);
    }

    #[test]
    fn the_tail_is_reported_honestly() {
        let _shared = sharing();
        let mut rv = Reverb::new(48000.0);
        let v = values(|v| v[DECAY] = 10_000.0);
        let mut l = vec![0.0; 256];
        let mut r = vec![0.0; 256];
        rv.process(&v, None, &mut l, &mut r);
        assert!(rv.tail as f32 >= 1.5 * 10.0 * 1.2 * 48000.0);
        // The tail is really gone by then: after the reported time, silence.
        let v = values(|v| v[DECAY] = 1000.0);
        let ir = impulse(&v, 48000.0, 4.0);
        let mut rv = Reverb::new(48000.0);
        rv.process(&v, None, &mut [0.0; 32], &mut [0.0; 32]);
        let end = rv.tail as usize;
        let peak = ir[..4800].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let late = ir[end.min(ir.len() - 4800)..]
            .iter()
            .fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(db(late) - db(peak) < -60.0, "{} dB", db(late) - db(peak));
    }

    #[test]
    fn automation_sweeps_stay_clean() {
        let _shared = sharing();
        // Size, decay, pre-delay and the filters jump every 1000 samples.
        let mut rv = Reverb::new(44100.0);
        let mut peak = 0.0f32;
        for k in 0..120 {
            let odd = k % 2 == 1;
            let v = values(|v| {
                v[SPACE] = 4.0;
                v[SIZE] = if odd { 100.0 } else { 0.0 };
                v[DECAY] = (if odd { 60.0 } else { 0.2 }) * 1000.0;
                v[PREDELAY] = if odd { 500.0 } else { 0.0 };
                v[LOW_CUT] = if odd { 1000.0 } else { 20.0 };
                v[HIGH_CUT] = if odd { 1000.0 } else { 20000.0 };
                v[PITCH] = (k % 4) as f32;
                v[FREEZE] = if k % 7 == 0 { 1.0 } else { 0.0 };
                v[SWELL] = if k % 3 == 0 { 1500.0 } else { 0.0 };
            });
            let mut l = noise(1000, k + 1, 0.5);
            let mut r = noise(1000, k + 2, 0.5);
            rv.process(&v, None, &mut l, &mut r);
            for x in l.iter().chain(&r) {
                assert!(x.is_finite());
                peak = peak.max(x.abs());
            }
        }
        assert!(peak < 8.0, "{peak}");
    }

    /// Swell moves the peak of the tail later (it builds up over the
    /// swell time) and keeps the level of the reverb about the same.
    #[test]
    fn swell_builds_the_tail_up() {
        let _shared = sharing();
        let sr = 48000.0;
        let peak_at = |swell: f32| {
            let v = values(|v| {
                v[SPACE] = 4.0;
                v[DECAY] = 6000.0;
                v[PREDELAY] = 0.0;
                v[EARLY] = 0.0;
                v[SWELL] = swell;
            });
            let ir = impulse(&v, sr, 3.0);
            // Energy in 50 ms windows: where is the loudest?
            let e: Vec<f32> = ir
                .chunks(2400)
                .map(|c| c.iter().map(|x| x * x).sum())
                .collect();
            let (i, _) = e
                .iter()
                .enumerate()
                .fold((0, 0.0f32), |m, (i, x)| if *x > m.1 { (i, *x) } else { m });
            i as f32 * 0.05
        };
        let (t0, t1) = (peak_at(0.0), peak_at(1000.0));
        eprintln!("tail peak: {t0:.2} s without swell, {t1:.2} s with 1 s swell");
        assert!(t0 < 0.3, "{t0}");
        assert!(t1 > 0.7 && t1 < 1.3, "{t1}");
        // Level on noise: within 3 dB of the plain tail.
        let level = |swell: f32| {
            let v = values(|v| {
                v[SPACE] = 4.0;
                v[DECAY] = 6000.0;
                v[SWELL] = swell;
            });
            let mut rv = Reverb::new(sr);
            let mut l = noise(48000 * 4, 3, 0.3);
            let mut r = noise(48000 * 4, 4, 0.3);
            run(&mut rv, &v, &mut l, &mut r);
            db(rms(&l[48000 * 2..]))
        };
        let (a, b) = (level(0.0), level(1000.0));
        eprintln!("level on noise: {a:.1} dB, with swell {b:.1} dB");
        assert!((a - b).abs() < 3.0, "{a} {b}");
    }

    #[test]
    fn switching_spaces_is_clean() {
        let _shared = sharing();
        let mut rv = Reverb::new(48000.0);
        let mut peak = 0.0f32;
        for s in 0..TABLE.len() * 2 {
            let v = values(|v| v[SPACE] = (s % TABLE.len()) as f32);
            let mut l = noise(12000, s as u32 + 1, 0.3);
            let mut r = noise(12000, s as u32 + 2, 0.3);
            run(&mut rv, &v, &mut l, &mut r);
            for x in l.iter().chain(&r) {
                assert!(x.is_finite());
                peak = peak.max(x.abs());
            }
        }
        assert!(peak < 4.0, "{peak}");
    }

    /// Loudness of a steady noise through each space (for tuning levels).
    #[test]
    fn levels_are_balanced_between_spaces() {
        let _shared = sharing();
        let mut all = Vec::new();
        for s in 0..TABLE.len() {
            for decay in [1.0f32, 4.0, 20.0] {
                let v = values(|v| {
                    v[SPACE] = s as f32;
                    v[DECAY] = decay * 1000.0;
                });
                let mut rv = Reverb::new(48000.0);
                let n = 48000 * 4;
                let mut l = noise(n, 11, 0.25);
                let mut r = noise(n, 12, 0.25);
                run(&mut rv, &v, &mut l, &mut r);
                let level = db(rms(&l[n / 2..])) - db(0.25 / 3f32.sqrt());
                eprintln!("{} decay {decay}: wet {level:+.1} dB", TABLE[s].name);
                all.push(level);
            }
        }
        let (lo, hi) = all
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        assert!(lo > -20.0 && hi < -3.0, "{lo} .. {hi}");
        // At ordinary and long decays the spaces sit within a few dB.
        let long: Vec<f32> = all.chunks(3).flat_map(|c| [c[1], c[2]]).collect();
        let (lo, hi) = long
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        assert!(hi - lo < 6.0, "{lo} .. {hi}");
    }

    /// Seconds this thread has run on a CPU (Linux, in 10 ms ticks).
    fn thread_cpu() -> Option<f64> {
        let s = std::fs::read_to_string("/proc/thread-self/stat").ok()?;
        let rest = &s[s.rfind(')')? + 2..];
        let f: Vec<&str> = rest.split_whitespace().collect();
        // utime and stime are fields 14 and 15 (11 and 12 after the name).
        let ticks: u64 = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
        Some(ticks as f64 / 100.0)
    }

    /// The cost per stereo sample stays small (run with --release).
    #[test]
    fn cost_is_low() {
        let _alone = TIMING.write().unwrap_or_else(|e| e.into_inner());
        for (name, v) in [
            ("Hall", values(|_| {})),
            (
                "Abyss with pitch and drive",
                values(|v| {
                    v[SPACE] = 6.0;
                    v[DECAY] = 30.0 * 1000.0;
                    v[PITCH] = 2.0;
                    v[DRIVE] = 40.0;
                    v[DUCKING] = 30.0;
                }),
            ),
        ] {
            // Ten seconds of audio, timed on this thread's own CPU clock
            // where Linux has one (other tests and builds running on the
            // machine would only make the wall clock look slower).
            let mut rv = Reverb::new(48000.0);
            let mut l = noise(48000, 1, 0.2);
            let mut r = noise(48000, 2, 0.2);
            let (wall, cpu) = (std::time::Instant::now(), thread_cpu());
            for _ in 0..10 {
                run(&mut rv, &v, &mut l, &mut r);
            }
            let secs = match (cpu, thread_cpu()) {
                (Some(a), Some(b)) if b > a => b - a,
                _ => wall.elapsed().as_secs_f64(),
            };
            eprintln!(
                "NIRUVERB {name}: {:.2} % of a core at 48 kHz",
                secs / 10.0 * 100.0
            );
            if !cfg!(debug_assertions) {
                assert!(secs < 0.5, "{secs} s for 10 s of audio");
            }
        }
    }
}

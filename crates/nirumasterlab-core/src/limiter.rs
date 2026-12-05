//! The true-peak limiter, copied from NIRUMASTER
//! (plugins/nirumaster/src/limiter.rs) with its settings given by `set`
//! instead of NIRUMASTER's parameter table. Everything else is unchanged.
//!
//! Detection: every sample interval of the (driven) input is interpolated
//! at 8x with a windowed-sinc FIR (48 taps per phase, flat within 0.01 dB
//! up to 0.46 of the sample rate), and the largest point is refined with a
//! parabola through its neighbours, so peaks between the samples are seen
//! even near the top of the band. Each position's required gain is
//! ceiling / peak (the peaks of the intervals on both sides count).
//!
//! Gain: the required gain is held at its minimum for `W + 2K` samples,
//! released (by the release time, or program dependent in Auto), and
//! smoothed with a `W` sample moving average. That gives a gain curve
//! that is a straight ramp down over `W` samples into each peak, flat at
//! or below the required gain for the `2K + 1` samples around it (the
//! span of the interpolator), and a ramp back up. The audio is delayed
//! by `2K + W - 1` samples to meet it: that is the look-ahead and the
//! latency (about 2.5 ms at 48 kHz).
use crate::filters::{coef, Smooth};

/// Interpolation: phases per sample and taps per phase.
pub const PHASES: usize = 8;
pub const TAPS: usize = 48;
/// The interpolator looks this far ahead.
pub const K: usize = TAPS / 2;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let h = x * 0.5;
    for k in 1..50 {
        term *= (h / k as f64) * (h / k as f64);
        sum += term;
        if term < 1e-14 * sum {
            break;
        }
    }
    sum
}

/// Windowed-sinc coefficients: `table[j][i]` is the weight of sample
/// `t - (K - 1) + i` for the point `t + j / PHASES` (j = 1 .. PHASES-1).
pub fn interp_table() -> [[f32; TAPS]; PHASES] {
    let mut t = [[0.0f32; TAPS]; PHASES];
    let beta = 6.0;
    let half = K as f64;
    for (j, row) in t.iter_mut().enumerate().skip(1) {
        let frac = j as f64 / PHASES as f64;
        let mut sum = 0.0;
        let mut w = [0.0f64; TAPS];
        for (i, wi) in w.iter_mut().enumerate() {
            // Distance from the point to the sample.
            let d = frac - (i as f64 - (K as f64 - 1.0));
            let x = std::f64::consts::PI * d;
            let sinc = if d.abs() < 1e-12 { 1.0 } else { x.sin() / x };
            let r = (d / half).clamp(-1.0, 1.0);
            let win = bessel_i0(beta * (1.0 - r * r).sqrt()) / bessel_i0(beta);
            *wi = sinc * win;
            sum += *wi;
        }
        for i in 0..TAPS {
            row[i] = (w[i] / sum) as f32;
        }
    }
    t
}

/// Whether the CPU has AVX (checked once). The AVX paths below are the
/// same code compiled for 256-bit registers: the same operations in the
/// same order, so the results are bit for bit the same (no FMA).
#[inline]
pub fn have_avx() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::sync::atomic::{AtomicU8, Ordering};
        static AVX: AtomicU8 = AtomicU8::new(0);
        match AVX.load(Ordering::Relaxed) {
            1 => true,
            2 => false,
            _ => {
                let has = std::is_x86_feature_detected!("avx")
                    && std::env::var_os("NIRUMASTERLAB_NO_AVX").is_none();
                AVX.store(if has { 1 } else { 2 }, Ordering::Relaxed);
                has
            }
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// A dot product written so that it vectorises (eight lanes).
#[inline(always)]
pub fn dot(row: &[f32; TAPS], x: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (r, v) in row.chunks_exact(8).zip(x[..TAPS].chunks_exact(8)) {
        for k in 0..8 {
            acc[k] += r[k] * v[k];
        }
    }
    (acc[0] + acc[4]) + (acc[1] + acc[5]) + ((acc[2] + acc[6]) + (acc[3] + acc[7]))
}

/// The largest absolute value in the interval after the sample at `K - 1`
/// of `x` (which holds `TAPS` samples) at the given phases, with the
/// samples at both ends (the 4x true peak of BS.1770 with `METER_PHASES`).
#[inline]
pub fn interval_peak(table: &[[f32; TAPS]; PHASES], x: &[f32], phases: &[usize]) -> f32 {
    let mut m = x[K - 1].abs().max(x[K].abs());
    for &j in phases {
        m = m.max(dot(&table[j], x).abs());
    }
    m
}

/// The vertex of a parabola through three points a peak's height lies in
/// (`b` the largest), or `b` when they do not form a peak.
#[inline]
fn vertex(a: f32, b: f32, c: f32) -> f32 {
    let curv = 0.5 * (a + c) - b;
    if curv >= -1e-12 {
        return b;
    }
    let slope = 0.5 * (c - a);
    let x = (-slope / (2.0 * curv)).clamp(-1.0, 1.0);
    b + slope * x + curv * x * x
}

/// The 8x detector of one channel: interval peaks refined between the
/// grid points.
#[derive(Clone)]
pub struct PeakDetector {
    hist: History,
    prev7: f32,
}

impl Default for PeakDetector {
    fn default() -> Self {
        PeakDetector {
            hist: History::default(),
            prev7: 0.0,
        }
    }
}

impl PeakDetector {
    pub fn reset(&mut self) {
        self.hist.reset();
        self.prev7 = 0.0;
    }

    /// Push a sample; the peak of the interval `K` samples back.
    #[inline]
    pub fn push(&mut self, table: &[[f32; TAPS]; PHASES], x: f32) -> f32 {
        #[cfg(target_arch = "x86_64")]
        {
            if have_avx() {
                // SAFETY: the CPU has AVX (checked above).
                return unsafe { self.push_avx(table, x) };
            }
        }
        self.push_body(table, x)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx")]
    unsafe fn push_avx(&mut self, table: &[[f32; TAPS]; PHASES], x: f32) -> f32 {
        self.push_body(table, x)
    }

    #[cfg(test)]
    pub fn push_plain(&mut self, table: &[[f32; TAPS]; PHASES], x: f32) -> f32 {
        self.push_body(table, x)
    }

    /// # Safety
    /// The CPU must have AVX.
    #[cfg(all(test, target_arch = "x86_64"))]
    pub unsafe fn push_avx_for_test(&mut self, table: &[[f32; TAPS]; PHASES], x: f32) -> f32 {
        self.push_avx(table, x)
    }

    #[inline(always)]
    fn push_body(&mut self, table: &[[f32; TAPS]; PHASES], x: f32) -> f32 {
        let h = self.hist.push(x);
        // v[0] is the previous interval's last point, v[1] the sample,
        // v[2..9] the points between, v[9] the next sample.
        let mut v = [0.0f32; PHASES + 2];
        v[0] = self.prev7;
        v[1] = h[K - 1];
        for j in 1..PHASES {
            v[j + 1] = dot(&table[j], h);
        }
        v[PHASES + 1] = h[K];
        self.prev7 = v[PHASES];
        let mut best = 1;
        for j in 2..=PHASES {
            if v[j].abs() > v[best].abs() {
                best = j;
            }
        }
        let raw = v[best].abs().max(v[PHASES + 1].abs());
        let s = if v[best] < 0.0 { -1.0 } else { 1.0 };
        raw.max(vertex(s * v[best - 1], s * v[best], s * v[best + 1]))
    }
}

/// The 4x points (BS.1770 true peak) are every second 8x point.
pub const METER_PHASES: [usize; 3] = [2, 4, 6];

/// A short history of one channel with contiguous reads of `TAPS`.
#[derive(Clone)]
pub struct History {
    buf: [f32; 2 * TAPS],
    pos: usize,
}

impl Default for History {
    fn default() -> Self {
        History {
            buf: [0.0; 2 * TAPS],
            pos: 0,
        }
    }
}

impl History {
    /// Push a sample; the last `TAPS` samples, oldest first.
    #[inline]
    pub fn push(&mut self, x: f32) -> &[f32] {
        self.buf[self.pos] = x;
        self.buf[self.pos + TAPS] = x;
        self.pos = (self.pos + 1) % TAPS;
        &self.buf[self.pos..self.pos + TAPS]
    }

    pub fn reset(&mut self) {
        self.buf = [0.0; 2 * TAPS];
        self.pos = 0;
    }
}

/// A sliding minimum over a fixed window (monotonic queue in a ring).
struct SlidingMin {
    vals: Vec<f32>,
    idx: Vec<u64>,
    head: usize,
    len: usize,
    window: u64,
    n: u64,
}

impl SlidingMin {
    fn new(window: usize) -> Self {
        SlidingMin {
            vals: vec![0.0; window + 1],
            idx: vec![0; window + 1],
            head: 0,
            len: 0,
            window: window as u64,
            n: 0,
        }
    }

    fn reset(&mut self) {
        self.head = 0;
        self.len = 0;
        self.n = 0;
    }

    #[inline]
    fn push(&mut self, v: f32) -> f32 {
        let cap = self.vals.len();
        // Drop larger values from the back.
        while self.len > 0 {
            let back = (self.head + self.len - 1) % cap;
            if self.vals[back] >= v {
                self.len -= 1;
            } else {
                break;
            }
        }
        let at = (self.head + self.len) % cap;
        self.vals[at] = v;
        self.idx[at] = self.n;
        self.len += 1;
        // Drop the front once it leaves the window.
        while self.idx[self.head] + self.window <= self.n {
            self.head = (self.head + 1) % cap;
            self.len -= 1;
        }
        self.n += 1;
        self.vals[self.head]
    }
}

pub struct Limiter {
    sr: f32,
    table: [[f32; TAPS]; PHASES],
    det: [PeakDetector; 2],
    prev_iv: f32,
    hold: SlidingMin,
    box_buf: Vec<f32>,
    box_pos: usize,
    box_sum: f64,
    w: usize,
    /// The longest ramp (the look-ahead the delay is built for).
    w_max: usize,
    /// The release scale of the character (1: as it always was).
    rel_mul: f32,
    env: f32,
    avg_gr: f32,
    avg_a: f32,
    rel: f32,
    release_ms: f32,
    auto: bool,
    delay: [Vec<f32>; 2],
    dpos: usize,
    drive: Smooth,
    drive_t: f32,
    ceiling: Smooth,
    ceiling_t: f32,
    /// Bypass crossfade (1 = limiting).
    on: Smooth,
    on_t: f32,
    pub peak_gr: f32,
    /// Counts samples to recompute the box sum (no drift).
    resum: usize,
}

/// Internal safety margin below the ceiling (dB).
const MARGIN_DB: f32 = 0.02;

impl Limiter {
    pub fn new(sr: f32) -> Self {
        let w = ((0.0015 * sr).round() as usize).max(8);
        let d = 2 * K + w - 1;
        let g = 1.0 - (-1.0 / (0.01 * sr)).exp();
        Limiter {
            sr,
            table: interp_table(),
            det: [PeakDetector::default(), PeakDetector::default()],
            prev_iv: 0.0,
            hold: SlidingMin::new(w + 2 * K),
            box_buf: vec![1.0; w],
            box_pos: 0,
            box_sum: w as f64,
            w,
            w_max: w,
            rel_mul: 1.0,
            env: 1.0,
            avg_gr: 0.0,
            avg_a: coef(sr, 800.0),
            rel: coef(sr, 100.0),
            release_ms: 100.0,
            auto: true,
            delay: [vec![0.0; d], vec![0.0; d]],
            dpos: 0,
            drive: Smooth::new(1.0, g),
            drive_t: 1.0,
            ceiling: Smooth::new(1.0, g),
            ceiling_t: 1.0,
            on: Smooth::new(1.0, g),
            on_t: 1.0,
            peak_gr: 0.0,
            resum: 0,
        }
    }

    /// The look-ahead delay in samples.
    pub fn latency(&self) -> usize {
        self.delay[0].len()
    }

    pub fn reset(&mut self) {
        self.det[0].reset();
        self.det[1].reset();
        self.prev_iv = 0.0;
        self.hold.reset();
        self.box_buf.fill(1.0);
        self.box_sum = self.w as f64;
        self.box_pos = 0;
        self.env = 1.0;
        self.avg_gr = 0.0;
        self.delay[0].fill(0.0);
        self.delay[1].fill(0.0);
        self.dpos = 0;
    }

    /// Drive into the limiter (dB), the ceiling (dBTP), the release (ms)
    /// and program dependent release. `on` false passes the audio (still
    /// delayed by the look-ahead).
    pub fn set(&mut self, on: bool, drive_db: f32, ceiling_db: f32, release_ms: f32, auto: bool) {
        self.on_t = if on { 1.0 } else { 0.0 };
        self.drive_t = niruaudio::dsp::db_to_gain(drive_db);
        self.ceiling_t = niruaudio::dsp::db_to_gain(ceiling_db - MARGIN_DB);
        self.release_ms = release_ms;
        self.auto = auto;
        self.update_release();
    }

    /// The ramp into a peak (samples, at most the built look-ahead) and
    /// the release scale: the limiter's character (0.15). The delay and
    /// the hold never change, so the latency stays the same; a shorter
    /// ramp starts later and is steeper (punchier, a little grittier).
    pub fn set_shape(&mut self, ramp: usize, release_scale: f32) {
        let w = ramp.clamp(8.min(self.w_max), self.w_max);
        if w != self.w {
            // Start the shorter or longer average from where the gain is.
            let g = (self.box_sum / self.w as f64) as f32;
            self.w = w;
            self.box_buf[..w].fill(g);
            self.box_pos = 0;
            self.box_sum = g as f64 * w as f64;
            self.resum = 0;
        }
        if release_scale != self.rel_mul {
            self.rel_mul = release_scale;
            self.update_release();
        }
    }

    /// The longest ramp (samples).
    pub fn max_ramp(&self) -> usize {
        self.w_max
    }

    /// The release follows the program; call once per block.
    pub fn update_release(&mut self) {
        let ms = if self.auto {
            // Short peaks recover quickly, steady limiting slowly (less
            // pumping and distortion on dense material).
            let gr = -niruaudio::dsp::gain_to_db(self.env.max(1e-6));
            let sustained = (self.avg_gr / gr.max(0.05)).clamp(0.0, 1.0);
            self.release_ms * (0.3 + 1.7 * sustained)
        } else {
            self.release_ms
        };
        let ms = if self.rel_mul != 1.0 {
            ms * self.rel_mul
        } else {
            ms
        };
        self.rel = coef(self.sr, ms.max(1.0));
    }

    /// Settle the smoothed settings at once (a new render or a reset).
    pub fn jump(&mut self) {
        self.drive.v = self.drive_t;
        self.ceiling.v = self.ceiling_t;
        self.on.v = self.on_t;
    }

    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        let on = self.on.next(self.on_t);
        let drive = 1.0 + (self.drive.next(self.drive_t) - 1.0) * on;
        let ceiling = self.ceiling.next(self.ceiling_t);
        let (l, r) = (l * drive, r * drive);
        // Detection, K samples behind the input.
        let iv = self.det[0]
            .push(&self.table, l)
            .max(self.det[1].push(&self.table, r));
        let peak = iv.max(self.prev_iv);
        self.prev_iv = iv;
        let need = if peak > ceiling { ceiling / peak } else { 1.0 };
        let held = self.hold.push(need);
        // Release: falls at once, rises with the release time.
        if held < self.env {
            self.env = held;
        } else {
            self.env += self.rel * (held - self.env);
        }
        self.avg_gr += self.avg_a * (-crate::filters::db_fast(self.env) - self.avg_gr);
        // Moving average over W.
        let old = self.box_buf[self.box_pos];
        self.box_buf[self.box_pos] = self.env;
        self.box_pos = (self.box_pos + 1) % self.w;
        self.box_sum += self.env as f64 - old as f64;
        self.resum += 1;
        if self.resum >= 4096 {
            self.resum = 0;
            self.box_sum = self.box_buf[..self.w].iter().map(|&x| x as f64).sum();
        }
        let g = ((self.box_sum / self.w as f64) as f32).min(1.0);
        // The delayed audio.
        let p = self.dpos;
        let dl = self.delay[0][p];
        let dr = self.delay[1][p];
        self.delay[0][p] = l;
        self.delay[1][p] = r;
        self.dpos = (p + 1) % self.delay[0].len();
        let gr_db = -crate::filters::db_fast(g);
        if gr_db > self.peak_gr {
            self.peak_gr = gr_db;
        }
        let g = 1.0 + (g - 1.0) * on;
        (dl * g, dr * g)
    }
}

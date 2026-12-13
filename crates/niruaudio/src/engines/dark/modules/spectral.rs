//! Spectral Freeze (0.16): the sound taken apart into 1025 frequency bins
//! (a 2048-point FFT, 75 % overlap) and put back together, with
//!
//! - A Freeze: how firmly the spectrum is held. 0 follows the input, half
//!   way smears it over a second or two, full holds the sound for ever
//!   (an endless drone of the last moment);
//! - B Blur: smears each bin into its neighbours (pitch turns to a cloud);
//! - C Scatter: random phase, different per side (wide, ghostly);
//! - D Tone: tilts the result dark (left) or bright (right).
//!
//! At A, B and C zero it gives back the input, 2048 samples late (about
//! 43 ms at 48 kHz): the wet sound comes like a short pre-delay. NIRUDARK
//! does not report that as latency, so the dry sound and every other
//! module stay where they are.
use super::{Ctl, Module};
use crate::dsp::fft::{hann, Complex, Fft};
use crate::dsp::Noise;
use crate::engines::dark::util::clear_some;
use std::f32::consts::{PI, TAU};

const N: usize = 2048;
const HOP: usize = N / 4;
const BINS: usize = N / 2 + 1;
/// Hann analysis and synthesis at 75 % overlap add up to 1.5.
const OLA: f32 = 1.0 / 1.5;

struct Channel {
    inp: Vec<f32>,
    out: Vec<f32>,
    pos: usize,
    mag: Vec<f32>,
    phase_in: Vec<f32>,
    phase_out: Vec<f32>,
    noise: Noise,
}

impl Channel {
    fn new(seed: u32) -> Self {
        Channel {
            inp: vec![0.0; N],
            out: vec![0.0; N],
            pos: 0,
            mag: vec![0.0; BINS],
            phase_in: vec![0.0; BINS],
            phase_out: vec![0.0; BINS],
            noise: Noise::new(seed.max(1)),
        }
    }

    fn reset(&mut self) {
        self.pos = 0;
        self.mag.fill(0.0);
        self.phase_in.fill(0.0);
        self.phase_out.fill(0.0);
    }
}

pub struct Spectral {
    fft: Fft,
    win: Vec<f32>,
    buf: Vec<Complex>,
    tmp: Vec<f32>,
    tilt: Vec<f32>,
    tilt_for: f32,
    ch: [Channel; 2],
    filled: usize,
    hold: f32,
    blur: f32,
    scatter: f32,
    /// Level match: the input and the resynthesised power (smoothed over
    /// frames) and the gain in use.
    p_in: f32,
    p_out: f32,
    gain: f32,
    /// The spread mode (`new_spread`), else None.
    spread: Option<Box<Spread>>,
    /// FFTs done in the last `process` call (a measure of its work).
    ffts: u32,
}

/// Stages of one side of a spread frame after the snapshot: the forward
/// FFT in two halves, the analysis in two halves of the bins, the shaping,
/// the resynthesis in two halves, the inverse FFT in two halves and the
/// overlap-add in two halves. Each piece is about the same work, so a
/// small block never carries more than a sliver of a frame (0.24; 0.21 had
/// five pieces a side, the FFTs and the analysis whole).
const SIDE_STAGES: usize = 11;
/// Stages of one spread frame (both sides).
const STAGES: usize = 2 * SIDE_STAGES;
/// The analysis and resynthesis halves split the bins here.
const MID_BIN: usize = BINS / 2 + 1;
/// Hop samples between stages (all are done well before the next hop).
const STAGE_EVERY: usize = HOP / (STAGES + 1);
/// The spread mode's own delay: one hop more than the plain module.
pub const SPREAD_DELAY: usize = HOP;
/// The spread mode's output ring.
const RING: usize = 2 * N;

/// The spread mode: a frame is taken (windowed) at its hop and worked
/// through in `STAGES` pieces over the next hop, so no block carries a
/// whole frame of both sides. The output is read `SPREAD_DELAY` samples
/// later than the plain module's, which makes it the plain module's
/// output, `SPREAD_DELAY` samples late, bit for bit.
struct Spread {
    bufs: [Vec<Complex>; 2],
    out: [Vec<f32>; 2],
    /// The next read in `out`.
    rpos: usize,
    /// Where the frame in work adds its first sample in `out`.
    base: usize,
    /// The next stage to run (1..=STAGES), STAGES + 1 when idle.
    stage: usize,
    hold: f32,
    blur: f32,
    scatter: f32,
    tilt: Vec<f32>,
    /// The frame's analysed power (between its stages).
    p_in: f32,
}

/// The analysis of one frame of side `ch` (the spectrum in `buf`): the
/// held magnitudes and the phases. Returns the frame's power.
fn analyse(ch: &mut Channel, buf: &[Complex], hold: f32, scatter: f32) -> f32 {
    analyse_bins(ch, buf, hold, scatter, 0..BINS, 0.0)
}

/// `analyse` over the bins in `bins`, the power added to `p_in` in bin
/// order (so two halves give the whole analysis bit for bit).
fn analyse_bins(
    ch: &mut Channel,
    buf: &[Complex],
    hold: f32,
    scatter: f32,
    bins: std::ops::Range<usize>,
    mut p_in: f32,
) -> f32 {
    // Freeze: the held magnitudes follow the input at a rate that falls
    // to nothing as A rises (per frame).
    let follow = (1.0 - hold).powi(3);
    let synth = hold.max(scatter);
    for k in bins {
        let z = buf[k];
        p_in += z.norm_sqr();
        let m = z.norm_sqr().sqrt();
        let p = z.im.atan2(z.re);
        ch.mag[k] += follow * (m - ch.mag[k]);
        // The phase advance: the input's own (exact resynthesis) or the
        // bin's centre frequency with random scatter.
        let mut d = p - ch.phase_in[k];
        d -= TAU * (d / TAU).round();
        ch.phase_in[k] = p;
        let centre = TAU * (k * HOP) as f32 / N as f32;
        let jitter = scatter * PI * ch.noise.next();
        let adv = d + synth * (centre + jitter - d);
        let mut q = ch.phase_out[k] + adv;
        q -= TAU * (q / TAU).round();
        ch.phase_out[k] = q;
    }
    p_in
}

/// Blur and tilt of side `ch`'s held magnitudes into `tmp`. Returns their
/// power.
fn shape(ch: &Channel, tmp: &mut [f32], blur: f32, tilt: &[f32]) -> f32 {
    // Blur: neighbouring bins share their energy (a few passes of a
    // three-tap smoother).
    let passes = (blur * 12.0).round() as usize;
    tmp.copy_from_slice(&ch.mag);
    for _ in 0..passes {
        let mut prev = tmp[0];
        for k in 1..BINS - 1 {
            let cur = tmp[k];
            tmp[k] = 0.25 * prev + 0.5 * cur + 0.25 * tmp[k + 1];
            prev = cur;
        }
    }
    let mut p_out = 0.0f32;
    for k in 0..BINS {
        let m = tmp[k] * tilt[k];
        p_out += m * m;
        tmp[k] = m;
    }
    p_out
}

/// The spectrum to resynthesise from side `ch`'s phases and the shaped
/// magnitudes in `tmp`, into `buf` (both halves).
fn resynth(ch: &Channel, tmp: &[f32], gain: f32, buf: &mut [Complex]) {
    resynth_bins(ch, tmp, gain, buf, 0..BINS);
}

/// `resynth` of the bins in `bins` (and their mirror images).
fn resynth_bins(
    ch: &Channel,
    tmp: &[f32],
    gain: f32,
    buf: &mut [Complex],
    bins: std::ops::Range<usize>,
) {
    for k in bins.clone() {
        let m = tmp[k] * gain;
        let (s, co) = ch.phase_out[k].sin_cos();
        let z = Complex::new(m * co, m * s);
        buf[k] = z;
        if (1..N / 2).contains(&k) {
            buf[N - k] = z.conj();
        }
    }
}

/// Overlap-add of samples `part` of a resynthesised frame `buf` into
/// `out` from `base`.
fn overlap_add(
    out: &mut [f32],
    base: usize,
    buf: &[Complex],
    win: &[f32],
    part: std::ops::Range<usize>,
) {
    // The rings are powers of two (N or RING): a mask, not a division.
    debug_assert!(out.len().is_power_of_two());
    let mask = out.len() - 1;
    for i in part {
        let j = (base + i) & mask;
        let y = buf[i].re * win[i] * OLA;
        if i < N - HOP {
            out[j] += y;
        } else {
            out[j] = y;
        }
    }
}

impl Spectral {
    pub fn new(_sr: f32, seed: u32) -> Self {
        Spectral {
            fft: Fft::new(N),
            win: hann(N),
            buf: vec![Complex::ZERO; N],
            tmp: vec![0.0; BINS],
            tilt: vec![1.0; BINS],
            tilt_for: f32::NAN,
            ch: [
                Channel::new(seed ^ 0x51ec),
                Channel::new(seed.wrapping_mul(747_796_405) ^ 0x2f1d),
            ],
            filled: 0,
            hold: 0.0,
            blur: 0.0,
            scatter: 0.0,
            p_in: 0.0,
            p_out: 0.0,
            gain: 1.0,
            spread: None,
            ffts: 0,
        }
    }

    /// The same effect with its work spread over the blocks of each hop
    /// (see `Spread`): the output is the plain module's, `SPREAD_DELAY`
    /// samples later.
    pub fn new_spread(sr: f32, seed: u32) -> Self {
        let mut s = Spectral::new(sr, seed);
        s.spread = Some(Box::new(Spread {
            bufs: [vec![Complex::ZERO; N], vec![Complex::ZERO; N]],
            out: [vec![0.0; RING], vec![0.0; RING]],
            rpos: 0,
            base: 0,
            stage: STAGES + 1,
            hold: 0.0,
            blur: 0.0,
            scatter: 0.0,
            tilt: vec![1.0; BINS],
            p_in: 0.0,
        }));
        s
    }

    /// FFTs done by the last `process` call (2048 points each).
    pub fn last_ffts(&self) -> u32 {
        self.ffts
    }

    fn frozen(&self) -> bool {
        self.hold > 0.995
    }

    /// The level match after a frame's analysis (`p_in`) and shaping
    /// (`p_out`).
    fn level(&mut self, p_in: f32, p_out: f32, hold: f32, scatter: f32) {
        // Keep the level: smearing in time and frequency spreads energy
        // thin, and frames with scattered phases add up as power, not
        // amplitude (about 3 dB less at 75 % overlap). A held spectrum
        // keeps the gain it had, so a frozen drone does not follow the
        // input's level.
        if hold < 0.9 {
            let synth = hold.max(scatter);
            let k = 0.05;
            self.p_in += k * (p_in - self.p_in);
            self.p_out += k * (p_out - self.p_out);
            if self.p_in > 1e-9 && self.p_out > 1e-9 {
                let coherent = 1.0 + synth * (1.0 / 0.7 - 1.0);
                let want = ((self.p_in / self.p_out).sqrt() * coherent).clamp(0.25, 4.0);
                self.gain += 0.1 * (want - self.gain);
            }
        }
    }

    /// One analysis and resynthesis frame for channel `c`.
    fn frame(&mut self, c: usize) {
        {
            let ch = &mut self.ch[c];
            // The input ring, oldest first, windowed.
            for i in 0..N {
                let x = ch.inp[(ch.pos + i) % N];
                self.buf[i] = Complex::new(x * self.win[i], 0.0);
            }
        }
        self.fft.forward(&mut self.buf);
        self.ffts += 1;
        let (hold, blur, scatter) = (self.hold, self.blur, self.scatter);
        let p_in = analyse(&mut self.ch[c], &self.buf, hold, scatter);
        let p_out = shape(&self.ch[c], &mut self.tmp, blur, &self.tilt);
        self.level(p_in, p_out, hold, scatter);
        resynth(&self.ch[c], &self.tmp, self.gain, &mut self.buf);
        self.fft.inverse(&mut self.buf);
        self.ffts += 1;
        // Overlap-add into the output ring (from `pos`, the oldest).
        let ch = &mut self.ch[c];
        overlap_add(&mut ch.out, ch.pos, &self.buf, &self.win, 0..N);
    }

    /// The spread mode at a hop: the rest of the last frame (never left
    /// normally), then the new frame's windowed input and its controls.
    fn spread_take(&mut self) {
        while self.spread.as_ref().is_some_and(|s| s.stage <= STAGES) {
            self.spread_stage();
        }
        let Some(sp) = self.spread.as_mut() else {
            return;
        };
        for c in 0..2 {
            let ch = &self.ch[c];
            for i in 0..N {
                let x = ch.inp[(ch.pos + i) % N];
                sp.bufs[c][i] = Complex::new(x * self.win[i], 0.0);
            }
        }
        sp.hold = self.hold;
        sp.blur = self.blur;
        sp.scatter = self.scatter;
        sp.tilt.copy_from_slice(&self.tilt);
        // Read SPREAD_DELAY samples after the plain module would.
        sp.base = (sp.rpos + SPREAD_DELAY) % RING;
        sp.stage = 1;
    }

    /// The spread frame's next stage.
    fn spread_stage(&mut self) {
        let Some(mut sp) = self.spread.take() else {
            return;
        };
        let st = sp.stage;
        let c = (st - 1) / SIDE_STAGES;
        let buf = &mut sp.bufs[c];
        match (st - 1) % SIDE_STAGES {
            0 => self.fft.run_half(buf, false, false),
            1 => {
                self.fft.run_half(buf, false, true);
                self.ffts += 1;
            }
            2 => sp.p_in = analyse_bins(&mut self.ch[c], buf, sp.hold, sp.scatter, 0..MID_BIN, 0.0),
            3 => {
                sp.p_in = analyse_bins(
                    &mut self.ch[c],
                    buf,
                    sp.hold,
                    sp.scatter,
                    MID_BIN..BINS,
                    sp.p_in,
                )
            }
            4 => {
                let p_out = shape(&self.ch[c], &mut self.tmp, sp.blur, &sp.tilt);
                self.level(sp.p_in, p_out, sp.hold, sp.scatter);
            }
            5 => resynth_bins(&self.ch[c], &self.tmp, self.gain, buf, 0..MID_BIN),
            6 => resynth_bins(&self.ch[c], &self.tmp, self.gain, buf, MID_BIN..BINS),
            7 => self.fft.run_half(buf, true, false),
            8 => {
                self.fft.run_half(buf, true, true);
                self.ffts += 1;
            }
            9 => overlap_add(&mut sp.out[c], sp.base, buf, &self.win, 0..N / 2),
            _ => overlap_add(&mut sp.out[c], sp.base, buf, &self.win, N / 2..N),
        }
        sp.stage += 1;
        self.spread = Some(sp);
    }

    fn process_spread(&mut self, l: &mut [f32], r: &mut [f32]) {
        for i in 0..l.len() {
            for (c, x) in [l[i], r[i]].into_iter().enumerate() {
                let ch = &mut self.ch[c];
                ch.inp[ch.pos] = if x.is_finite() { x } else { 0.0 };
            }
            if let Some(sp) = self.spread.as_mut() {
                let p = sp.rpos;
                l[i] = sp.out[0][p];
                r[i] = sp.out[1][p];
                sp.out[0][p] = 0.0;
                sp.out[1][p] = 0.0;
                sp.rpos = (p + 1) % RING;
            }
            for ch in self.ch.iter_mut() {
                ch.pos = (ch.pos + 1) % N;
            }
            self.filled += 1;
            let off = self.filled % HOP;
            if off == 0 {
                self.spread_take();
            } else {
                while self
                    .spread
                    .as_ref()
                    .is_some_and(|s| s.stage <= STAGES && off >= s.stage * STAGE_EVERY)
                {
                    self.spread_stage();
                }
            }
        }
    }
}

impl Module for Spectral {
    fn set(&mut self, c: &Ctl) {
        self.hold = c.a;
        self.blur = c.b;
        self.scatter = c.c;
        if (c.d - self.tilt_for).abs() > 1e-3 {
            self.tilt_for = c.d;
            // -3 to +3 dB per octave around 1 kHz-ish (bin 43 at 48 kHz).
            let slope = (c.d - 0.5) * 6.0 / 6.020_6;
            for (k, t) in self.tilt.iter_mut().enumerate() {
                let r = (k.max(1) as f32 / 43.0).max(1.0 / 43.0);
                *t = r.powf(slope).clamp(0.06, 16.0);
            }
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.ffts = 0;
        if self.spread.is_some() {
            self.process_spread(l, r);
            return;
        }
        for i in 0..l.len() {
            for (c, x) in [l[i], r[i]].into_iter().enumerate() {
                let ch = &mut self.ch[c];
                ch.inp[ch.pos] = if x.is_finite() { x } else { 0.0 };
            }
            // The output is read where the next input goes: N samples old.
            let pos = self.ch[0].pos;
            l[i] = self.ch[0].out[pos];
            r[i] = self.ch[1].out[pos];
            self.ch[0].out[pos] = 0.0;
            self.ch[1].out[pos] = 0.0;
            for ch in self.ch.iter_mut() {
                ch.pos = (ch.pos + 1) % N;
            }
            self.filled += 1;
            if self.filled % HOP == 0 {
                self.frame(0);
                self.frame(1);
            }
        }
    }

    fn reset(&mut self) {
        for c in self.ch.iter_mut() {
            c.reset();
        }
        self.filled = 0;
        self.tilt_for = f32::NAN;
        self.p_in = 0.0;
        self.p_out = 0.0;
        self.gain = 1.0;
        if let Some(sp) = self.spread.as_mut() {
            sp.rpos = 0;
            sp.stage = STAGES + 1;
            sp.p_in = 0.0;
        }
    }

    fn clear(&mut self, pos: &mut usize, budget: usize) -> bool {
        let [a, b] = &mut self.ch;
        let mut none: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
        let [sa, sb] = match self.spread.as_mut() {
            Some(sp) => &mut sp.out,
            None => &mut none,
        };
        clear_some(
            [
                &mut a.inp[..],
                &mut a.out[..],
                &mut b.inp[..],
                &mut b.out[..],
                &mut sa[..],
                &mut sb[..],
            ]
            .into_iter(),
            pos,
            budget,
        )
    }

    fn tail(&self) -> f32 {
        if self.frozen() {
            return f32::INFINITY;
        }
        // The frame delay, and what the held spectrum takes to let go.
        let follow = (1.0 - self.hold).powi(3).max(1e-4);
        let frames = (1000f32.ln() / follow).min(2000.0);
        let late = if self.spread.is_some() {
            SPREAD_DELAY as f32
        } else {
            0.0
        };
        (N as f32 + late + frames * HOP as f32) / 44100.0
    }
}

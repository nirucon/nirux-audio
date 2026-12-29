//! Voices: a sample or a synthetic layer started at a sub-sample time,
//! with the hit's gain, the slot's pitch and fade-out; a bank of them per
//! slot; the slot's bus (tone, level, pan); the original's duck; the room.
//! The same code renders offline and plays live, sample by sample, so the
//! two agree and no block size changes the sound.
use crate::samples::{hermite, SampleSet};
use crate::slot::{pan_gains, RoundRobin, Slot, Source};
use crate::synth::{SynthKind, SynthVoice};
use niruaudio::dsp::{Biquad, Noise, Shape};

/// Voices per slot (one more fades out a stolen one).
pub const VOICES: usize = 6;
/// Voices that sound at once per slot before the oldest is let go.
pub const POLY: usize = 4;
/// A stolen or stopped voice fades over this (ms).
pub const KILL_MS: f32 = 3.0;

#[derive(Clone, Debug)]
enum Play {
    Idle,
    Sample {
        layer: u16,
        rr: u16,
        /// The read position in the sample (samples).
        pos: f64,
        step: f64,
        /// Reads the slot's previous set (it was swapped while sounding).
        prev: bool,
    },
    Synth(SynthVoice),
}

/// One sounding hit.
#[derive(Clone, Debug)]
pub struct Voice {
    play: Play,
    /// Output samples to wait before the first.
    wait: u32,
    gain: f32,
    env: f32,
    env_k: f32,
    /// Output samples after the start where the fade-out begins.
    env_from: u32,
    t: u32,
    fade: f32,
    fade_step: f32,
    /// When it started (for stealing the oldest).
    pub age: u64,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            play: Play::Idle,
            wait: 0,
            gain: 0.0,
            env: 1.0,
            env_k: 1.0,
            env_from: 0,
            t: 0,
            fade: 1.0,
            fade_step: 0.0,
            age: 0,
        }
    }
}

impl Voice {
    pub fn active(&self) -> bool {
        !matches!(self.play, Play::Idle)
    }
    fn fading(&self) -> bool {
        self.fade_step > 0.0
    }
    fn kill(&mut self, sr: f32) {
        if self.active() && !self.fading() {
            self.fade_step = 1.0 / (KILL_MS * 0.001 * sr).max(1.0);
        }
    }
    fn uses_prev(&self) -> bool {
        matches!(self.play, Play::Sample { prev: true, .. })
    }
    fn uses_samples(&self) -> bool {
        matches!(self.play, Play::Sample { .. })
    }

    /// One output sample (left, right).
    #[inline]
    fn tick(&mut self, cur: Option<&SampleSet>, prev: Option<&SampleSet>) -> (f32, f32) {
        if self.wait > 0 {
            self.wait -= 1;
            return (0.0, 0.0);
        }
        let (l, r) = match &mut self.play {
            Play::Idle => return (0.0, 0.0),
            Play::Synth(v) => {
                let s = v.tick();
                if v.done() {
                    self.play = Play::Idle;
                    return (0.0, 0.0);
                }
                (s, s)
            }
            Play::Sample {
                layer,
                rr,
                pos,
                step,
                prev: p,
            } => {
                let set = if *p { prev } else { cur };
                let Some(smp) = set.and_then(|s| s.get(*layer as usize, *rr as usize)) else {
                    self.play = Play::Idle;
                    return (0.0, 0.0);
                };
                let n = smp.len();
                if *pos >= n as f64 {
                    self.play = Play::Idle;
                    return (0.0, 0.0);
                }
                let k = pos.floor() as isize;
                let f = (*pos - k as f64) as f32;
                let rd = |c: &[f32]| -> f32 {
                    let g = |i: isize| -> f32 {
                        if i < 0 || i as usize >= c.len() {
                            0.0
                        } else {
                            c[i as usize]
                        }
                    };
                    hermite(g(k - 1), g(k), g(k + 1), g(k + 2), f)
                };
                let l = rd(&smp.ch[0]);
                let r = if smp.ch.len() > 1 { rd(&smp.ch[1]) } else { l };
                *pos += *step;
                (l, r)
            }
        };
        if self.t >= self.env_from {
            self.env *= self.env_k;
        }
        self.t = self.t.saturating_add(1);
        let mut g = self.gain * self.env;
        if self.fading() {
            self.fade -= self.fade_step;
            if self.fade <= 0.0 {
                self.play = Play::Idle;
                return (0.0, 0.0);
            }
            g *= self.fade;
        }
        if self.env < 1e-4 {
            self.play = Play::Idle;
        }
        (l * g, r * g)
    }
}

/// What a voice plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Synth(SynthKind),
    Samples,
}

/// What starting a voice needs from its hit.
#[derive(Clone, Copy, Debug)]
pub struct Strike {
    /// Where the hit's onset is, in output samples (sub-sample).
    pub onset: f64,
    pub velocity: f32,
    /// The hit's detected pitch (Hz, 0 none).
    pub pitch_hz: f32,
    /// Extra shift (samples) from PHASE ALIGN.
    pub nudge: f64,
}

/// The voices of one slot and its round robin.
#[derive(Clone, Debug)]
pub struct Bank {
    pub voices: [Voice; VOICES],
    rr_next: [u16; 16],
    rr_last: [u16; 16],
    rng: Noise,
    clock: u64,
    seed: u32,
}

impl Bank {
    pub fn new(seed: u32) -> Bank {
        Bank {
            voices: Default::default(),
            rr_next: [0; 16],
            rr_last: [u16::MAX; 16],
            rng: Noise::new(0x9e37_79b9 ^ seed.wrapping_mul(7919)),
            clock: 0,
            seed,
        }
    }

    pub fn reset(&mut self) {
        *self = Bank::new(self.seed);
    }

    /// A bank with this one's round robin and seed but no voices: the
    /// next `start` on it picks the same sample (PHASE ALIGN's probe).
    pub fn probe(&self) -> Bank {
        Bank {
            voices: Default::default(),
            rr_next: self.rr_next,
            rr_last: self.rr_last,
            rng: self.rng,
            clock: self.clock,
            seed: self.seed,
        }
    }

    /// Whether any voice sounds.
    pub fn busy(&self) -> bool {
        self.voices.iter().any(|v| v.active())
    }

    /// Whether a voice still reads the previous sample set.
    pub fn uses_prev(&self) -> bool {
        self.voices.iter().any(|v| v.active() && v.uses_prev())
    }

    /// The sample set was swapped: voices playing samples now read the
    /// previous set and fade out.
    pub fn swapped(&mut self, sr: f32) {
        for v in self.voices.iter_mut() {
            if let Play::Sample { prev, .. } = &mut v.play {
                if *prev {
                    // A second swap before the first faded: stop at once.
                    v.play = Play::Idle;
                } else {
                    *prev = true;
                    v.kill(sr);
                }
            }
        }
    }

    /// Stop every voice with a short fade.
    pub fn release_all(&mut self, sr: f32) {
        for v in self.voices.iter_mut() {
            v.kill(sr);
        }
    }

    /// Start a voice for `strike` at output time `now`, playing the
    /// slot's source. A start in the past begins at once; with
    /// `skip_late` (offline) it begins that far into the sound, so it
    /// stays exact.
    pub fn start(
        &mut self,
        slot: &Slot,
        set: Option<&SampleSet>,
        strike: &Strike,
        now: u64,
        sr: f32,
        skip_late: bool,
    ) {
        let what = match &slot.source {
            Source::Synth(k) => What::Synth(*k),
            Source::Samples(_) => What::Samples,
            _ => return,
        };
        self.start_with(slot, what, set, strike, now, sr, skip_late);
    }

    /// `start` with what to play given apart from the slot (the real-time
    /// engine keeps its sample sets itself).
    #[allow(clippy::too_many_arguments)]
    pub fn start_with(
        &mut self,
        slot: &Slot,
        what: What,
        set: Option<&SampleSet>,
        strike: &Strike,
        now: u64,
        sr: f32,
        skip_late: bool,
    ) {
        let ratio = 2f64.powf(slot.pitch.clamp(-48.0, 48.0) as f64 / 12.0);
        let decay = slot.decay_ms;
        let sign = if slot.invert { -1.0 } else { 1.0 };
        let vg = slot.velocity_gain(strike.velocity) * sign;
        self.clock += 1;
        let (play, own_onset, gain, step) = match what {
            What::Synth(k) => {
                let hz = if k == SynthKind::TomTone && slot.follow_pitch && strike.pitch_hz > 0.0 {
                    strike.pitch_hz * ratio as f32
                } else {
                    k.base_hz() * ratio as f32
                };
                let scale = if decay > 0.0 {
                    (decay / k.natural_ms()).clamp(0.02, 4.0)
                } else {
                    1.0
                };
                let seed = self.seed.wrapping_mul(1_000_003) ^ (self.clock as u32);
                let v = SynthVoice::new(k, sr, hz, scale, seed);
                let o = v.onset();
                (Play::Synth(v), o, vg, 1.0)
            }
            What::Samples => {
                let Some(set) = set else { return };
                let Some(li) = set.layer_for(strike.velocity) else {
                    return;
                };
                let n = set.layers[li].rr.len();
                if n == 0 {
                    return;
                }
                let li16 = li.min(15);
                let rr = match slot.round_robin {
                    RoundRobin::Off => 0,
                    RoundRobin::Cycle => {
                        let r = self.rr_next[li16] as usize % n;
                        self.rr_next[li16] = ((r + 1) % n) as u16;
                        r
                    }
                    RoundRobin::Random => {
                        let mut r = ((self.rng.next() * 0.5 + 0.5) * n as f32) as usize % n;
                        if n > 1 && r == self.rr_last[li16] as usize {
                            r = (r + 1) % n;
                        }
                        r
                    }
                };
                self.rr_last[li16] = rr as u16;
                let smp = &set.layers[li].rr[rr];
                let g = if slot.auto_gain {
                    1.0 / smp.peak.max(1e-6)
                } else {
                    smp.gain
                };
                (
                    Play::Sample {
                        layer: li as u16,
                        rr: rr as u16,
                        pos: 0.0,
                        step: ratio,
                        prev: false,
                    },
                    smp.onset,
                    vg * g,
                    ratio,
                )
            }
        };
        // The voice's own onset lands on the hit's.
        let at = strike.onset + strike.nudge - own_onset / step;
        let (wait, skip) = if at >= now as f64 {
            let first = at.ceil();
            ((first - now as f64) as u32, (first - at) * step)
        } else if skip_late {
            (0, (now as f64 - at) * step)
        } else {
            (0, 0.0)
        };
        let mut play = play;
        match &mut play {
            Play::Sample { pos, .. } => *pos = skip,
            Play::Synth(v) => {
                // Synthetic layers start on the sample; a late one skips.
                let whole = skip.round() as usize;
                if skip_late && whole > 0 {
                    for _ in 0..whole.min(1 << 20) {
                        v.tick();
                    }
                }
            }
            Play::Idle => {}
        }
        let (env_k, env_from) = match (what, decay > 0.0) {
            (What::Samples, true) => (
                10f32.powf(-3.0 / (decay * 0.001 * sr).max(1.0)),
                (own_onset / step).max(0.0) as u32,
            ),
            _ => (1.0, 0),
        };
        // Let go of the oldest when too many sound.
        let sounding = self
            .voices
            .iter()
            .filter(|v| v.active() && !v.fading())
            .count();
        if sounding >= POLY {
            if let Some(v) = self
                .voices
                .iter_mut()
                .filter(|v| v.active() && !v.fading())
                .min_by_key(|v| v.age)
            {
                v.kill(sr);
            }
        }
        let idx = match self.voices.iter().position(|v| !v.active()) {
            Some(i) => i,
            None => {
                // Every voice busy: take the oldest fading one.
                (0..VOICES)
                    .min_by_key(|&i| (!self.voices[i].fading(), self.voices[i].age))
                    .unwrap_or(0)
            }
        };
        self.voices[idx] = Voice {
            play,
            wait,
            gain,
            env: 1.0,
            env_k,
            env_from,
            t: 0,
            fade: 1.0,
            fade_step: 0.0,
            age: self.clock,
        };
    }

    /// One output sample of every voice (left, right).
    #[inline]
    pub fn tick(&mut self, cur: Option<&SampleSet>, prev: Option<&SampleSet>) -> (f32, f32) {
        let mut l = 0.0;
        let mut r = 0.0;
        for v in self.voices.iter_mut() {
            if v.active() {
                let (a, b) = v.tick(cur, prev);
                l += a;
                r += b;
            }
        }
        (l, r)
    }

    /// Whether any voice plays samples.
    pub fn plays_samples(&self) -> bool {
        self.voices.iter().any(|v| v.active() && v.uses_samples())
    }
}

/// A slot's bus: the tone tilt, then level and pan, all smoothed (10 ms).
#[derive(Clone, Debug)]
pub struct Bus {
    lp_a: f32,
    zl: f32,
    zr: f32,
    k: f32,
    gl: f32,
    gr: f32,
    lo: f32,
    hi: f32,
}

impl Bus {
    pub fn new(sr: f32) -> Bus {
        let fc = 800.0f32;
        Bus {
            lp_a: 1.0 - (-2.0 * std::f32::consts::PI * fc / sr.max(8000.0)).exp(),
            zl: 0.0,
            zr: 0.0,
            k: niruaudio::dsp::time_coef(sr.max(8000.0), 10.0),
            gl: 0.0,
            gr: 0.0,
            lo: 1.0,
            hi: 1.0,
        }
    }

    /// The gains the bus moves toward.
    pub fn targets(slot: &Slot) -> [f32; 4] {
        let lvl = crate::detect::db_lin(slot.level_db.clamp(-120.0, 24.0));
        let lvl = if slot.level_db <= -60.0 { 0.0 } else { lvl };
        let (pl, pr) = pan_gains(slot.pan);
        let t = slot.tone.clamp(-1.0, 1.0) * 6.0;
        [
            lvl * pl,
            lvl * pr,
            crate::detect::db_lin(-t),
            crate::detect::db_lin(t),
        ]
    }

    /// Jump to the targets (a new render, a reset).
    pub fn settle(&mut self, t: &[f32; 4]) {
        self.gl = t[0];
        self.gr = t[1];
        self.lo = t[2];
        self.hi = t[3];
    }

    pub fn reset(&mut self) {
        self.zl = 0.0;
        self.zr = 0.0;
    }

    #[inline]
    pub fn tick(&mut self, l: f32, r: f32, t: &[f32; 4]) -> (f32, f32) {
        let k = self.k;
        self.gl += (t[0] - self.gl) * k;
        self.gr += (t[1] - self.gr) * k;
        self.lo += (t[2] - self.lo) * k;
        self.hi += (t[3] - self.hi) * k;
        self.zl += self.lp_a * (l - self.zl);
        self.zr += self.lp_a * (r - self.zr);
        let yl = self.zl * self.lo + (l - self.zl) * self.hi;
        let yr = self.zr * self.lo + (r - self.zr) * self.hi;
        (yl * self.gl, yr * self.gr)
    }
}

/// The original's gain under REPLACE: ramps (raised cosine) to 0 before a
/// replaced hit and back to 1 before a hit that is kept, each ending
/// `DUCK_MARGIN_MS` before the onset.
#[derive(Clone, Debug)]
pub struct Duck {
    events: [(f64, f32); 64],
    count: usize,
    g: f32,
    from: f32,
    to: f32,
    pos: u32,
    len: u32,
}

/// A duck ramp ends this long before the hit's onset (ms).
pub const DUCK_MARGIN_MS: f32 = 0.25;

impl Default for Duck {
    fn default() -> Self {
        Duck {
            events: [(0.0, 1.0); 64],
            count: 0,
            g: 1.0,
            from: 1.0,
            to: 1.0,
            pos: 0,
            len: 0,
        }
    }
}

impl Duck {
    pub fn reset(&mut self) {
        *self = Duck::default();
    }

    /// The gain now (1 when nothing is ducked).
    pub fn gain(&self) -> f32 {
        self.g
    }

    /// Ask for `target` (0 or 1) in place `onset - margin` (output
    /// samples), ramping over `len` samples before it. Events must come in
    /// time order (a full queue drops the oldest).
    pub fn push(&mut self, onset: f64, target: f32, len: u32, margin: f64) {
        let at = onset - margin - len as f64;
        if self.count == self.events.len() {
            self.events.copy_within(1.., 0);
            self.count -= 1;
        }
        self.events[self.count] = (at, target);
        self.count += 1;
        self.len = len.max(1);
    }

    /// The gain for output sample `now`.
    #[inline]
    pub fn tick(&mut self, now: u64) -> f32 {
        while self.count > 0 && self.events[0].0 <= now as f64 {
            let t = self.events[0].1;
            self.events.copy_within(1..self.count, 0);
            self.count -= 1;
            if (t - self.to).abs() > 1e-6 || (t - self.g).abs() > 1e-6 {
                self.from = self.g;
                self.to = t;
                self.pos = 0;
            }
        }
        if self.pos < self.len && (self.g - self.to).abs() > 1e-7 {
            self.pos += 1;
            let x = self.pos as f32 / self.len as f32;
            let s = 0.5 - 0.5 * (std::f32::consts::PI * x).cos();
            self.g = self.from + (self.to - self.from) * s;
            if self.pos >= self.len {
                self.g = self.to;
            }
        }
        self.g
    }
}

/// A small room: four delay lines in a feedback matrix, damped, mono in,
/// stereo out. Its buffers are made once for the largest size.
#[derive(Clone, Debug)]
pub struct Room {
    lines: [Vec<f32>; 4],
    idx: [usize; 4],
    len: [usize; 4],
    damp: [f32; 4],
    damp_a: f32,
    fb: f32,
    sr: f32,
    size: f32,
    pre: Biquad,
}

const ROOM_MS: [f32; 4] = [29.7, 37.1, 41.1, 43.7];

impl Room {
    pub fn new(sr: f32) -> Room {
        let sr = sr.max(8000.0);
        let max = |ms: f32| (ms * 1.7 * 0.001 * sr) as usize + 2;
        let mut pre = Biquad::default();
        pre.design(Shape::HighPass, sr, 120.0, 0.7, 0.0);
        let mut r = Room {
            lines: [
                vec![0.0; max(ROOM_MS[0])],
                vec![0.0; max(ROOM_MS[1])],
                vec![0.0; max(ROOM_MS[2])],
                vec![0.0; max(ROOM_MS[3])],
            ],
            idx: [0; 4],
            len: [1; 4],
            damp: [0.0; 4],
            damp_a: 1.0 - (-2.0 * std::f32::consts::PI * 5500.0 / sr).exp(),
            fb: 0.0,
            sr,
            size: -1.0,
            pre,
        };
        r.set_size(0.4);
        r
    }

    /// Size 0..1: the lines' lengths and the decay (about 0.3 to 2.5 s).
    pub fn set_size(&mut self, size: f32) {
        let size = size.clamp(0.0, 1.0);
        if (size - self.size).abs() < 1e-4 {
            return;
        }
        self.size = size;
        let scale = 0.6 + 1.0 * size;
        for k in 0..4 {
            self.len[k] =
                ((ROOM_MS[k] * scale * 0.001 * self.sr) as usize).clamp(1, self.lines[k].len() - 1);
            if self.idx[k] >= self.len[k] {
                self.idx[k] = 0;
            }
        }
        let t60 = 0.3 + 2.2 * size * size;
        let d = ROOM_MS[1] * scale * 0.001;
        self.fb = 10f32.powf(-3.0 * d / t60);
    }

    pub fn reset(&mut self) {
        for l in self.lines.iter_mut() {
            l.iter_mut().for_each(|v| *v = 0.0);
        }
        self.damp = [0.0; 4];
        self.pre.reset();
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> (f32, f32) {
        let x = self.pre.tick(x);
        let mut o = [0.0f32; 4];
        for k in 0..4 {
            o[k] = self.lines[k][self.idx[k]];
        }
        // Hadamard mix.
        let h = [
            o[0] + o[1] + o[2] + o[3],
            o[0] - o[1] + o[2] - o[3],
            o[0] + o[1] - o[2] - o[3],
            o[0] - o[1] - o[2] + o[3],
        ];
        for k in 0..4 {
            let v = h[k] * 0.5 * self.fb;
            self.damp[k] += self.damp_a * (v - self.damp[k]);
            let w = self.damp[k] + x * 0.35;
            self.lines[k][self.idx[k]] = if w.is_finite() { w } else { 0.0 };
            self.idx[k] += 1;
            if self.idx[k] >= self.len[k] {
                self.idx[k] = 0;
            }
        }
        (0.6 * (o[0] + o[2]), 0.6 * (o[1] + o[3]))
    }
}

/// The widest PHASE ALIGN search (samples): 2 ms at 192 kHz.
pub const MAX_LAG: usize = 384;

/// PHASE ALIGN: the lag (samples, within ±`max_lag`, sub-sample) that
/// best lines up `voice` (the slot's low band from the onset on) with
/// `orig` (the original's low band, starting `max_lag` before the same
/// onset). Positive: the voice should come later. 0 when there is too
/// little to compare.
pub fn best_lag(orig: &[f32], voice: &[f32], max_lag: usize) -> f64 {
    let max_lag = max_lag.min(MAX_LAG);
    let w = voice.len();
    if w < 16 || orig.len() < w + 2 * max_lag {
        return 0.0;
    }
    let corr = |lag: usize| -> f64 {
        // orig index for voice[j] at this lag: j + lag.
        let mut s = 0.0f64;
        for j in 0..w {
            s += orig[j + lag] as f64 * voice[j] as f64;
        }
        s
    };
    let n = 2 * max_lag + 1;
    let mut best = max_lag;
    let mut bv = f64::NEG_INFINITY;
    // On the stack: the real-time plugin calls this too.
    let mut vals = [0.0f64; 2 * MAX_LAG + 1];
    for (lag, v) in vals[..n].iter_mut().enumerate() {
        *v = corr(lag);
        if *v > bv {
            bv = *v;
            best = lag;
        }
    }
    if bv <= 0.0 {
        return 0.0;
    }
    let mut off = 0.0;
    if best > 0 && best + 1 < n {
        let (a, b, c) = (vals[best - 1], vals[best], vals[best + 1]);
        let den = a - 2.0 * b + c;
        if den.abs() > 1e-12 {
            off = (0.5 * (a - c) / den).clamp(-0.5, 0.5);
        }
    }
    best as f64 + off - max_lag as f64
}

/// The low band PHASE ALIGN compares (200 Hz), run from rest.
pub fn low_band(x: impl Iterator<Item = f32>, sr: f32, out: &mut Vec<f32>) {
    let mut f = Biquad::default();
    f.design(Shape::LowPass, sr, 200.0, 0.707, 0.0);
    let mut g = Biquad::default();
    g.design(Shape::LowPass, sr, 200.0, 0.707, 0.0);
    out.clear();
    for v in x {
        out.push(g.tick(f.tick(v)));
    }
}

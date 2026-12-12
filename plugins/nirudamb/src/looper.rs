//! Decaying memory loopers (0.22): one per channel. A loop is recorded at
//! a bar line for a whole number of bars, then plays; on every pass it is
//! written back a little worse, like a tape loop wearing out: the highs go,
//! wow and flutter grow, noise creeps in, the pitch wanders and the level
//! sinks. Hold stops the wear. The buffers come from the loader thread
//! (`live::Inbox::loops`), so nothing here allocates on the audio thread.

/// The longest loop (seconds). 8 bars at 60 BPM in 4/4.
pub const LOOP_MAX_S: f32 = 32.0;
/// The crossfade over the loop's seam (seconds).
pub const SEAM_S: f32 = 0.012;
/// The fade when a loop stops or is cleared (seconds).
pub const FADE_S: f32 = 0.02;

/// The loop's state (`cN_loop`): Empty clears it.
pub const L_EMPTY: usize = 0;
pub const L_RECORD: usize = 1;
pub const L_PLAY: usize = 2;
pub const L_DUB: usize = 3;
pub const L_STOP: usize = 4;

pub const LOOP_STATES: [&str; 5] = ["Empty", "Record", "Play", "Overdub", "Stop"];
pub const LOOP_BARS: [&str; 4] = ["1 bar", "2 bars", "4 bars", "8 bars"];
pub const LOOP_BAR_COUNT: [f64; 4] = [1.0, 2.0, 4.0, 8.0];
pub const LOOP_SOURCES: [&str; 3] = ["Channel", "Input", "Mix"];
pub const LOOP_CHARS: [&str; 4] = ["Tape", "Dust", "Drown", "Ghost"];

/// The buffer: `LOOP_MAX_S` and the seam, stereo.
pub struct LoopBuf {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

impl LoopBuf {
    pub fn frames_for(rate: f32) -> usize {
        (LOOP_MAX_S * rate) as usize + (SEAM_S * rate) as usize + 8
    }

    pub fn new(rate: f32) -> Box<Self> {
        let n = Self::frames_for(rate);
        Box::new(Self {
            l: vec![0.0; n],
            r: vec![0.0; n],
        })
    }
}

/// How a character wears a loop at full Decay, per pass.
#[derive(Clone, Copy, Debug)]
pub struct Wear {
    /// The lowpass the loop passes through once per pass (Hz).
    pub cutoff: f32,
    /// The level lost per pass (0..1).
    pub loss: f32,
    /// Wow (slow) and flutter (fast) depth, in milliseconds per pass.
    pub wow: f32,
    pub flutter: f32,
    /// Hiss added per pass, and dust (clicks per second).
    pub hiss: f32,
    pub dust: f32,
    /// The pitch wanders (a slow drift of the read point, ms per pass).
    pub drift: f32,
}

pub const WEAR: [Wear; 4] = [
    // Tape: the highs go, wow and flutter, a little hiss.
    Wear {
        cutoff: 5200.0,
        loss: 0.10,
        wow: 0.55,
        flutter: 0.06,
        hiss: 0.0016,
        dust: 0.0,
        drift: 0.10,
    },
    // Dust: band-limited, crackles and hiss grow.
    Wear {
        cutoff: 7000.0,
        loss: 0.08,
        wow: 0.12,
        flutter: 0.02,
        hiss: 0.0030,
        dust: 6.0,
        drift: 0.02,
    },
    // Drown: dark fast, the pitch sinks and smears.
    Wear {
        cutoff: 2600.0,
        loss: 0.07,
        wow: 0.30,
        flutter: 0.03,
        hiss: 0.0006,
        dust: 0.0,
        drift: 0.45,
    },
    // Ghost: the highs stay longer, the level fades away.
    Wear {
        cutoff: 11000.0,
        loss: 0.24,
        wow: 0.20,
        flutter: 0.04,
        hiss: 0.0004,
        dust: 0.0,
        drift: 0.05,
    },
];

/// What the looper does with this block.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Decay 0..1 (0: the loop stays as recorded).
    pub decay: f32,
    pub character: usize,
    pub hold: bool,
    /// Output gain.
    pub level: f32,
    /// Overdub: the source is added on top of the loop as it plays.
    pub dub: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Empty,
    /// Waiting for the bar line to record.
    Armed,
    Recording,
    Playing,
    /// Waiting for the bar line to play from the top.
    Cued,
    Stopped,
}

pub struct Looper {
    pub buf: Option<Box<LoopBuf>>,
    pub phase: Phase,
    /// The loop's length in frames (0 when empty).
    pub len: usize,
    /// The length being recorded.
    rec_len: usize,
    /// Frames to record: the loop and its seam.
    want: usize,
    rec: usize,
    seam: usize,
    pub pos: usize,
    /// Passes played since recorded.
    pub passes: u32,
    /// End the recording at the next bar line (a second press).
    end_at_bar: bool,
    lp: [f32; 2],
    rng: u32,
    /// Wow, flutter and drift phases (radians and a random walk).
    wow_ph: f32,
    flut_ph: f32,
    drift: f32,
    drift_to: f32,
    /// The output fade (stop, clear, play).
    gain: f32,
    gain_to: f32,
    rate: f32,
    /// Peak of the last block (for the meters).
    pub peak: f32,
    /// Bumped whenever the loop's audio changed (recorded, a pass that
    /// wore or overdubbed it, cleared, restored): the loader copies it
    /// out for a plugin's state when it moved (0.23).
    pub gen: u32,
}

impl Looper {
    pub fn new(rate: f32, seed: u32) -> Self {
        Self {
            buf: None,
            phase: Phase::Empty,
            len: 0,
            rec_len: 0,
            want: 0,
            rec: 0,
            seam: ((SEAM_S * rate) as usize).max(16),
            pos: 0,
            passes: 0,
            end_at_bar: false,
            lp: [0.0; 2],
            rng: seed.wrapping_mul(2654435761).max(1),
            wow_ph: 0.0,
            flut_ph: 0.0,
            drift: 0.0,
            drift_to: 0.0,
            gain: 0.0,
            gain_to: 0.0,
            rate,
            peak: 0.0,
            gen: 0,
        }
    }

    /// The most frames a loop can hold (0 without a buffer).
    pub fn capacity(&self) -> usize {
        self.buf
            .as_ref()
            .map(|b| b.l.len().saturating_sub(self.seam + 2))
            .unwrap_or(0)
    }

    /// Record `frames` from the next bar line (a loop playing goes on
    /// until then and is replaced).
    pub fn arm(&mut self, frames: usize) {
        let cap = self.capacity();
        if cap == 0 {
            return;
        }
        self.rec_len = frames.clamp(1, cap);
        self.want = self.rec_len + self.seam;
        self.rec = 0;
        self.end_at_bar = false;
        // A loop playing goes on until the bar line, then fades as the new
        // one is recorded over it.
        self.phase = Phase::Armed;
    }

    /// A second press while recording: the loop ends at the next bar line.
    pub fn close(&mut self) {
        if self.phase == Phase::Recording {
            self.end_at_bar = true;
        }
    }

    /// Play from the top at the next bar line (from Stop), or go on.
    pub fn play(&mut self) {
        match self.phase {
            Phase::Stopped => self.phase = Phase::Cued,
            Phase::Recording => self.close(),
            _ => {}
        }
    }

    pub fn stop(&mut self) {
        match self.phase {
            Phase::Playing | Phase::Cued => {
                self.phase = Phase::Stopped;
                self.gain_to = 0.0;
            }
            Phase::Armed | Phase::Recording => {
                // Nothing kept: back to empty.
                self.clear();
            }
            _ => {}
        }
    }

    /// Forget the loop (fades out).
    pub fn clear(&mut self) {
        if self.phase != Phase::Empty {
            self.gen = self.gen.wrapping_add(1);
        }
        self.phase = Phase::Empty;
        self.gain_to = 0.0;
        self.rec = 0;
        self.end_at_bar = false;
    }

    pub fn has_loop(&self) -> bool {
        matches!(self.phase, Phase::Playing | Phase::Cued | Phase::Stopped)
    }

    /// The loop as it sounds now (for the app's session), if it has one.
    pub fn held(&self) -> Option<(&[f32], &[f32])> {
        let b = self.buf.as_ref()?;
        (self.has_loop() && self.len > 0).then(|| (&b.l[..self.len], &b.r[..self.len]))
    }

    /// A loop from the app's last session: kept stopped (not on the audio
    /// thread: it may allocate the buffer).
    pub fn restore(&mut self, l: &[f32], r: &[f32]) -> bool {
        if self.buf.is_none() {
            self.buf = Some(LoopBuf::new(self.rate));
        }
        let cap = self.capacity();
        let n = l.len().min(r.len()).min(cap);
        if n < 64 {
            return false;
        }
        let b = self.buf.as_mut().unwrap();
        b.l[..n].copy_from_slice(&l[..n]);
        b.r[..n].copy_from_slice(&r[..n]);
        self.len = n;
        self.rec_len = n;
        self.pos = 0;
        self.passes = 0;
        self.gain = 0.0;
        self.gain_to = 0.0;
        self.phase = Phase::Stopped;
        self.gen = self.gen.wrapping_add(1);
        true
    }

    /// A loop the loader filled into `buf` (`len` frames, at this rate):
    /// it takes the buffer's place and is kept stopped. The old buffer is
    /// returned to be freed elsewhere. On the audio thread: no allocation.
    pub fn restore_buf(&mut self, buf: Box<LoopBuf>, len: usize) -> Option<Box<LoopBuf>> {
        let old = self.buf.replace(buf);
        let cap = self.capacity();
        let n = len.min(cap);
        self.len = n;
        self.rec_len = n;
        self.rec = 0;
        self.end_at_bar = false;
        self.pos = 0;
        self.passes = 0;
        self.gain = 0.0;
        self.gain_to = 0.0;
        self.lp = [0.0; 2];
        self.phase = if n >= 64 {
            Phase::Stopped
        } else {
            Phase::Empty
        };
        self.gen = self.gen.wrapping_add(1);
        old
    }

    /// Progress through the loop (or the recording) 0..1.
    pub fn progress(&self) -> f32 {
        match self.phase {
            Phase::Recording => self.rec as f32 / self.rec_len.max(1) as f32,
            Phase::Playing | Phase::Stopped | Phase::Cued => {
                self.pos as f32 / self.len.max(1) as f32
            }
            _ => 0.0,
        }
    }

    /// Fold the recording's tail over its head, so the seam does not click.
    fn seal(&mut self) {
        let (len, seam) = (self.rec_len, self.seam);
        if let Some(b) = self.buf.as_mut() {
            for i in 0..seam.min(len) {
                let w = i as f32 / seam as f32;
                b.l[i] = b.l[i] * w + b.l[len + i] * (1.0 - w);
                b.r[i] = b.r[i] * w + b.r[len + i] * (1.0 - w);
            }
        }
    }

    /// One block. `input` is the source, `out` gets the loop added;
    /// `bar_at` is the frame of a bar line in this block, if any.
    pub fn process(
        &mut self,
        input: (&[f32], &[f32]),
        out: (&mut [f32], &mut [f32]),
        bar_at: Option<usize>,
        s: &Settings,
    ) {
        let n = out.0.len();
        let (ol, or) = out;
        let mut peak = 0.0f32;
        if self.buf.is_none() || (self.phase == Phase::Empty && self.gain <= 0.0) {
            self.peak = 0.0;
            self.gain = 0.0;
            self.len = 0;
            self.passes = 0;
            return;
        }
        let wear = WEAR[s.character.min(WEAR.len() - 1)];
        let d = s.decay.clamp(0.0, 1.0);
        let wearing = d > 0.0 && !s.hold;
        // Per pass values spread over the samples of one pass.
        let a = if wearing {
            let fc = wear.cutoff * (1.0 - 0.55 * d) + 400.0;
            let fc = (fc / (1.0 + 2.0 * d)).max(300.0);
            1.0 - (-std::f32::consts::TAU * fc / self.rate).exp()
        } else {
            1.0
        };
        let keep = if wearing { 1.0 - wear.loss * d } else { 1.0 };
        let ms = self.rate * 0.001;
        let wow_d = wear.wow * d * ms;
        let flut_d = wear.flutter * d * ms;
        let drift_d = wear.drift * d * ms;
        let hiss = wear.hiss * d;
        let dust_p = wear.dust * d / self.rate;
        let wow_w = std::f32::consts::TAU * 0.55 / self.rate;
        let flut_w = std::f32::consts::TAU * 6.3 / self.rate;
        let fade = 1.0 / (FADE_S * self.rate);
        for i in 0..n {
            if bar_at == Some(i) {
                match self.phase {
                    Phase::Armed => {
                        self.phase = Phase::Recording;
                        self.rec = 0;
                        self.gain_to = 0.0;
                    }
                    Phase::Cued => {
                        self.phase = Phase::Playing;
                        self.pos = 0;
                        self.gain_to = 1.0;
                    }
                    Phase::Recording if self.end_at_bar && self.rec > 0 => {
                        // A shorter loop: what was recorded up to here,
                        // and its seam.
                        self.rec_len = self.rec;
                        self.want = self.rec + self.seam;
                        self.end_at_bar = false;
                    }
                    _ => {}
                }
            }
            if self.gain < self.gain_to {
                self.gain = (self.gain + fade).min(self.gain_to);
            } else if self.gain > self.gain_to {
                self.gain = (self.gain - fade).max(self.gain_to);
            }
            let (xl, xr) = (input.0[i], input.1[i]);
            if self.phase == Phase::Recording {
                let b = self.buf.as_mut().unwrap();
                b.l[self.rec] = xl;
                b.r[self.rec] = xr;
                self.rec += 1;
                if self.rec >= self.want {
                    // The seam: the tail beyond the loop folds over its
                    // head; play goes on where the loop now is.
                    self.seal();
                    self.len = self.rec_len;
                    self.pos = (self.want - self.len) % self.len.max(1);
                    self.passes = 0;
                    self.phase = Phase::Playing;
                    self.gain = 0.0;
                    self.gain_to = 1.0;
                    self.lp = [0.0; 2];
                    self.gen = self.gen.wrapping_add(1);
                    continue;
                }
            }
            let playing = self.phase == Phase::Playing;
            if self.len == 0 || !(playing || self.gain > 0.0) {
                if self.phase == Phase::Empty && self.gain <= 0.0 {
                    self.len = 0;
                    self.passes = 0;
                }
                continue;
            }
            let len = self.len;
            let pos = self.pos.min(len - 1);
            let b = self.buf.as_mut().unwrap();
            let (yl, yr) = if wearing && playing {
                // Read a little ahead of the write point (what was written
                // a pass ago): the offset moves with wow, flutter and
                // drift, and since the loop is written back, the warp
                // grows each pass.
                let off = 2.0
                    + wow_d * (1.0 + self.wow_ph.sin())
                    + flut_d * (1.0 + self.flut_ph.sin())
                    + drift_d * (1.0 + self.drift);
                let rp = pos as f32 + off;
                let i0 = rp.floor();
                let f = rp - i0;
                let i0 = i0 as usize % len;
                let i1 = (i0 + 1) % len;
                (
                    b.l[i0] + (b.l[i1] - b.l[i0]) * f,
                    b.r[i0] + (b.r[i1] - b.r[i0]) * f,
                )
            } else {
                (b.l[pos], b.r[pos])
            };
            let g = self.gain * s.level;
            ol[i] += yl * g;
            or[i] += yr * g;
            peak = peak.max((yl * g).abs()).max((yr * g).abs());
            if playing {
                let (mut wl, mut wr) = if wearing {
                    self.lp[0] += a * (yl - self.lp[0]);
                    self.lp[1] += a * (yr - self.lp[1]);
                    let mut h = hiss * noise(&mut self.rng);
                    if dust_p > 0.0 && (noise(&mut self.rng) * 0.5 + 0.5) < dust_p {
                        h += 0.04 * d * noise(&mut self.rng);
                    }
                    // `keep` is the loss of one pass: each sample is
                    // written once a pass.
                    (self.lp[0] * keep + h, self.lp[1] * keep + h)
                } else {
                    (b.l[pos], b.r[pos])
                };
                if s.dub {
                    wl += xl;
                    wr += xr;
                }
                // A loop that builds up is held below clipping.
                b.l[pos] = soft(wl);
                b.r[pos] = soft(wr);
                self.wow_ph += wow_w;
                if self.wow_ph > std::f32::consts::TAU {
                    self.wow_ph -= std::f32::consts::TAU;
                }
                self.flut_ph += flut_w * (1.0 + 0.2 * self.drift);
                if self.flut_ph > std::f32::consts::TAU {
                    self.flut_ph -= std::f32::consts::TAU;
                }
                self.drift += (self.drift_to - self.drift) * 2e-6;
            }
            self.pos = pos + 1;
            if self.pos >= len {
                self.pos = 0;
                if playing {
                    self.passes = self.passes.saturating_add(1);
                    // The drift takes a new aim each pass.
                    self.drift_to = noise(&mut self.rng);
                    if wearing || s.dub {
                        self.gen = self.gen.wrapping_add(1);
                    }
                }
            }
        }
        self.peak = peak;
    }
}

/// White noise -1..1 (xorshift).
#[inline]
fn noise(rng: &mut u32) -> f32 {
    *rng ^= *rng << 13;
    *rng ^= *rng >> 17;
    *rng ^= *rng << 5;
    (*rng as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// Unity below 0.9, then a smooth knee towards 1.2.
#[inline]
fn soft(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.9 {
        x
    } else {
        let over = a - 0.9;
        x.signum() * (0.9 + 0.3 * over / (0.3 + over))
    }
}

/// Frames in `bars` bars of `beats_per_bar` at `bpm`, halved until they fit
/// in `cap` (at least one bar, or `cap`).
pub fn loop_frames(bars: f64, beats_per_bar: f64, bpm: f64, rate: f32, cap: usize) -> usize {
    let bar = beats_per_bar * 60.0 / bpm.max(1.0) * rate as f64;
    let mut b = bars.max(1.0);
    while b > 1.0 && b * bar > cap as f64 {
        b *= 0.5;
    }
    ((b * bar).round() as usize).clamp(1, cap.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    fn settings(decay: f32, character: usize) -> Settings {
        Settings {
            decay,
            character,
            hold: false,
            level: 1.0,
            dub: false,
        }
    }

    fn looper() -> Looper {
        let mut l = Looper::new(SR, 7);
        l.buf = Some(LoopBuf::new(SR));
        l
    }

    fn tone(n: usize, k0: usize, f: f32) -> Vec<f32> {
        (0..n)
            .map(|i| 0.5 * (std::f32::consts::TAU * f * (k0 + i) as f32 / SR).sin())
            .collect()
    }

    /// Run `frames` through in blocks of 256, bar lines every `bar` frames
    /// from frame `first`; returns the output.
    fn run(
        lp: &mut Looper,
        src: &dyn Fn(usize, usize) -> Vec<f32>,
        frames: usize,
        bar: usize,
        first: usize,
        s: &Settings,
        k0: usize,
    ) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames);
        let mut k = 0;
        while k < frames {
            let n = 256.min(frames - k);
            let x = src(k0 + k, n);
            let t = k0 + k;
            let bar_at = (0..n).find(|i| t + i >= first && (t + i - first) % bar == 0);
            let mut l = vec![0.0; n];
            let mut r = vec![0.0; n];
            lp.process((&x, &x), (&mut l, &mut r), bar_at, s);
            out.extend_from_slice(&l);
            k += n;
        }
        out
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn records_at_the_bar_and_plays_back_as_recorded() {
        let mut lp = looper();
        let bar = 24000;
        lp.arm(bar * 2);
        assert_eq!(lp.phase, Phase::Armed);
        let src = |k: usize, n: usize| tone(n, k, 220.0);
        // 1000 frames before the bar: nothing; then 2 bars and the seam.
        let s = settings(0.0, 0);
        let o = run(&mut lp, &src, 1000 + 2 * bar + 2000, bar, 1000, &s, 0);
        assert!(o[..1000 + 2 * bar].iter().all(|v| *v == 0.0));
        assert_eq!(lp.phase, Phase::Playing);
        assert_eq!(lp.len, 2 * bar);
        // Playing, the loop is the recording (the fade in aside) and in
        // step with the bar lines: frame j of the loop is source frame
        // 1000 + j.
        let o = run(&mut lp, &src, 2 * bar, bar, 1000, &s, 1000 + 2 * bar + 2000);
        let start = 1000 + 2 * bar + 2000;
        for (i, v) in o.iter().enumerate().skip(2000) {
            let j = (start + i - 1000) % (2 * bar);
            if j < lp.seam + 4 {
                continue;
            }
            let want = 0.5 * (std::f32::consts::TAU * 220.0 * (1000 + j) as f32 / SR).sin();
            assert!((v - want).abs() < 1e-5, "{i}: {v} {want}");
        }
    }

    #[test]
    fn decay_darkens_and_lowers_each_pass_and_hold_keeps_it() {
        let bar = 12000;
        for character in 0..LOOP_CHARS.len() {
            let mut lp = looper();
            lp.arm(bar);
            // A low tone and bright noise: the highs to lose.
            let src = |k: usize, n: usize| {
                (0..n)
                    .map(|i| {
                        let mut x = (k + i) as u32 ^ 0x9e37_79b9;
                        x ^= x >> 16;
                        x = x.wrapping_mul(0x7feb_352d);
                        x ^= x >> 15;
                        x = x.wrapping_mul(0x846c_a68b);
                        x ^= x >> 16;
                        let t = (k + i) as f32 / SR;
                        0.3 * (std::f32::consts::TAU * 150.0 * t).sin()
                            + (x as f32 / u32::MAX as f32 - 0.5) * 0.4
                    })
                    .collect::<Vec<f32>>()
            };
            let s0 = settings(0.0, character);
            run(&mut lp, &src, bar + 2000, bar, 0, &s0, 0);
            let silent = |_: usize, n: usize| vec![0.0f32; n];
            let s = settings(0.8, character);
            let first = run(&mut lp, &silent, bar, bar, 0, &s, 0);
            let mut later = Vec::new();
            for _ in 0..8 {
                later = run(&mut lp, &silent, bar, bar, 0, &s, 0);
            }
            let hf = |x: &[f32]| rms(&x.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
            assert!(rms(&later) < rms(&first) * 0.9, "{character} level");
            assert!(
                hf(&later) / rms(&later) < hf(&first) / rms(&first) * 0.8,
                "{character} highs"
            );
            assert!(lp.passes >= 8);
            // Hold: the loop no longer changes.
            let mut h = s;
            h.hold = true;
            let a = run(&mut lp, &silent, bar, bar, 0, &h, 0);
            let b = run(&mut lp, &silent, bar, bar, 0, &h, 0);
            assert_eq!(a, b, "{character} hold");
            assert!(later.iter().all(|v| v.is_finite() && v.abs() < 1.3));
        }
    }

    #[test]
    fn overdub_adds_and_stays_below_clipping() {
        let bar = 9600;
        let mut lp = looper();
        lp.arm(bar);
        let src = |k: usize, n: usize| tone(n, k, 110.0);
        let s = settings(0.0, 0);
        run(&mut lp, &src, bar + 1000, bar, 0, &s, 0);
        let one = rms(&run(&mut lp, &|_, n| vec![0.0; n], bar, bar, 0, &s, 0));
        let mut d = s;
        d.dub = true;
        for _ in 0..12 {
            run(&mut lp, &src, bar, bar, 0, &d, 0);
        }
        let many = run(&mut lp, &|_, n| vec![0.0; n], bar, bar, 0, &s, 0);
        assert!(rms(&many) > one * 1.3);
        assert!(many.iter().all(|v| v.abs() <= 1.2));
    }

    #[test]
    fn stop_and_clear_fade_and_play_starts_at_the_bar() {
        let bar = 4800;
        let mut lp = looper();
        lp.arm(bar);
        let src = |k: usize, n: usize| tone(n, k, 330.0);
        let s = settings(0.0, 0);
        run(&mut lp, &src, bar + 1200, bar, 0, &s, 0);
        lp.stop();
        let o = run(&mut lp, &|_, n| vec![0.0; n], bar, bar, 0, &s, 0);
        // A fade (FADE_S), no click, then silence.
        let f = (FADE_S * SR) as usize + 2;
        assert!(o[f..].iter().all(|v| *v == 0.0));
        let steps = o
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(steps < 0.1, "{steps}");
        assert_eq!(lp.phase, Phase::Stopped);
        lp.play();
        assert_eq!(lp.phase, Phase::Cued);
        let o = run(&mut lp, &|_, n| vec![0.0; n], bar * 2, bar, 300, &s, 0);
        assert!(o[..300].iter().all(|v| *v == 0.0));
        assert!(rms(&o[300 + f..]) > 0.2);
        assert_eq!(lp.phase, Phase::Playing);
        lp.clear();
        let o = run(&mut lp, &|_, n| vec![0.0; n], bar, bar, 0, &s, 0);
        assert!(o[f..].iter().all(|v| *v == 0.0));
        assert!(!lp.has_loop());
    }

    #[test]
    fn a_second_press_ends_the_recording_at_the_next_bar() {
        let bar = 4800;
        let mut lp = looper();
        lp.arm(bar * 8);
        let src = |k: usize, n: usize| tone(n, k, 220.0);
        let s = settings(0.0, 0);
        run(&mut lp, &src, bar + 100, bar, 0, &s, 0);
        assert_eq!(lp.phase, Phase::Recording);
        lp.close();
        run(&mut lp, &src, bar * 2, bar, 0, &s, bar + 100);
        assert_eq!(lp.phase, Phase::Playing);
        assert_eq!(lp.len, 2 * bar);
    }

    #[test]
    fn lengths_fit_the_buffer() {
        let cap = (LOOP_MAX_S * SR) as usize;
        // 8 bars at 120: 16 s.
        assert_eq!(loop_frames(8.0, 4.0, 120.0, SR, cap), 16 * 48000);
        // 8 bars at 40 BPM would be 48 s: 4 bars (24 s).
        assert_eq!(loop_frames(8.0, 4.0, 40.0, SR, cap), 24 * 48000);
        // One bar longer than the buffer: the buffer.
        assert_eq!(loop_frames(1.0, 4.0, 5.0, SR, cap), cap);
    }

    #[test]
    fn a_restored_loop_waits_stopped_and_plays_from_the_bar() {
        let mut lp = Looper::new(SR, 3);
        let x: Vec<f32> = tone(9600, 0, 200.0);
        assert!(lp.restore(&x, &x));
        assert_eq!(lp.phase, Phase::Stopped);
        assert_eq!(lp.held().map(|h| h.0.len()), Some(9600));
        lp.play();
        let s = settings(0.0, 0);
        let o = run(&mut lp, &|_, n| vec![0.0; n], 9600, 4800, 100, &s, 0);
        assert!(o[..100].iter().all(|v| *v == 0.0));
        assert!(rms(&o[2000..]) > 0.2);
    }

    #[test]
    fn no_buffer_no_sound_and_no_panic() {
        let mut lp = Looper::new(SR, 1);
        lp.arm(1000);
        assert_eq!(lp.phase, Phase::Empty);
        let mut l = vec![0.0; 64];
        let mut r = vec![0.0; 64];
        let x = vec![0.3; 64];
        lp.process((&x, &x), (&mut l, &mut r), Some(0), &settings(0.5, 1));
        assert!(l.iter().all(|v| *v == 0.0));
    }
}

/// A loop's audio outside the engine (0.23): kept in a plugin's state,
/// chopped to PULSE.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoopAudio {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub rate: f32,
}

/// The longest encoded text a state keeps per looper (characters): about
/// 32 s of stereo at 48 kHz after deflate. A loop over it is not kept.
pub const KEEP_MAX_CHARS: usize = 12 << 20;

/// A loop as text for a plugin's state: `L1 rate frames channels` and the
/// 16-bit samples (dithered, the left and right planes each as
/// differences from the sample before) deflated and in base64. Mono when
/// both sides are the same. Not on the audio thread.
pub fn encode(a: &LoopAudio) -> String {
    let n = if a.r.is_empty() {
        a.l.len()
    } else {
        a.l.len().min(a.r.len())
    };
    let mono = a.r.is_empty() || a.l[..n] == a.r[..n];
    let chans: Vec<&[f32]> = if mono {
        vec![&a.l[..n]]
    } else {
        vec![&a.l[..n], &a.r[..n]]
    };
    let mut raw = Vec::with_capacity(n * 2 * chans.len());
    let mut rng = 0x2545_f491u32;
    for ch in chans.iter() {
        let mut prev = 0i16;
        for &x in ch.iter() {
            // TPDF dither of one bit.
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            let d1 = (rng & 0xffff) as f32 / 65536.0;
            let d2 = (rng >> 16) as f32 / 65536.0;
            let v = (x.clamp(-1.0, 1.0) * 32767.0 + d1 - d2).round();
            let q = v.clamp(-32768.0, 32767.0) as i16;
            raw.extend_from_slice(&q.wrapping_sub(prev).to_le_bytes());
            prev = q;
        }
    }
    let z = miniz_oxide::deflate::compress_to_vec(&raw, 6);
    format!(
        "L1 {} {} {} {}",
        a.rate.round() as u32,
        n,
        chans.len(),
        b64_encode(&z)
    )
}

/// A loop from `encode`'s text (None when it is not one).
pub fn decode(text: &str) -> Option<LoopAudio> {
    let mut it = text.split_ascii_whitespace();
    if it.next()? != "L1" {
        return None;
    }
    let rate: u32 = it.next()?.parse().ok()?;
    let n: usize = it.next()?.parse().ok()?;
    let ch: usize = it.next()?.parse().ok()?;
    if !(1..=2).contains(&ch) || n == 0 || n > 400 * 192_000 || !(8000..=768_000).contains(&rate) {
        return None;
    }
    let z = b64_decode(it.next()?)?;
    let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(&z, n * 2 * ch).ok()?;
    if raw.len() != n * 2 * ch {
        return None;
    }
    let mut planes = vec![Vec::with_capacity(n); ch];
    for (k, p) in planes.iter_mut().enumerate() {
        let mut prev = 0i16;
        for i in 0..n {
            let o = (k * n + i) * 2;
            let d = i16::from_le_bytes([raw[o], raw[o + 1]]);
            prev = prev.wrapping_add(d);
            p.push(prev as f32 / 32767.0);
        }
    }
    let l = planes.remove(0);
    let r = planes.pop().unwrap_or_else(|| l.clone());
    Some(LoopAudio {
        l,
        r,
        rate: rate as f32,
    })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let w = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                s.push(B64[(w >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut rev = [255u8; 256];
    for (i, &c) in B64.iter().enumerate() {
        rev[c as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut w, mut bits) = (0u32, 0u32);
    for ch in s.bytes() {
        if ch == b'=' {
            break;
        }
        let v = rev[ch as usize];
        if v == 255 {
            return None;
        }
        let v = v as u32;
        w = w << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((w >> bits & 0xff) as u8);
        }
    }
    Some(out)
}

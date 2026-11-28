//! Broken media: dropouts, stutters (a slice repeated, like a skipping CD
//! or a stuck groove) and stretches (the playback drags slower and lower,
//! then lets go), free or on the song's grid.
//!
//! On the grid every step decides from a hash of the seed and the step's
//! number in the song, so a render plays the same glitches every time and
//! at the same places, wherever playback starts. Free, the decisions come
//! from a generator seeded at reset (repeatable from the start of a
//! render). Everything reads from a 4 second history buffer; the live
//! signal is never delayed, so there is no latency.
use crate::dsp::{hash, hash01, rand01};
use niruaudio::dsp::Noise;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    None,
    Drop,
    Stutter,
    Stretch,
}

impl Event {
    pub fn code(self) -> f32 {
        match self {
            Event::None => 0.0,
            Event::Drop => 1.0,
            Event::Stutter => 2.0,
            Event::Stretch => 3.0,
        }
    }
}

/// Chances (0..1) and the grid, set per sub-block.
#[derive(Clone, Copy, Debug, Default)]
pub struct BreakCtl {
    pub drop: f32,
    pub stutter: f32,
    pub stretch: f32,
    /// Step length in quarter notes, 0 for free.
    pub grid_beats: f64,
    pub seed: u32,
}

impl BreakCtl {
    pub fn any(&self) -> bool {
        self.drop > 0.0 || self.stutter > 0.0 || self.stretch > 0.0
    }
}

pub struct Breaks {
    sr: f32,
    buf: [Vec<f32>; 2],
    mask: usize,
    w: usize,
    pub event: Event,
    /// Samples left in the event.
    left: usize,
    len: usize,
    /// Stutter: slice start (absolute write index) and length.
    slice_start: usize,
    slice_len: usize,
    slice_pos: usize,
    /// Stretch: read position (samples behind the write head) and speed.
    lag: f32,
    end_speed: f32,
    /// 0 = live, 1 = event output.
    blend: f32,
    /// The event is over and fading back to live.
    ending: bool,
    fade_in: f32,
    fade_out: f32,
    /// Free mode.
    rng: Noise,
    seed: u32,
    countdown: usize,
    /// Grid mode: the last step seen.
    last_step: Option<i64>,
    /// Events started (for tests).
    pub count: u32,
}

impl Breaks {
    pub fn new(sr: f32) -> Self {
        let len = ((sr * 4.0) as usize).next_power_of_two();
        let mut b = Breaks {
            sr,
            buf: [vec![0.0; len], vec![0.0; len]],
            mask: len - 1,
            w: 0,
            event: Event::None,
            left: 0,
            len: 1,
            slice_start: 0,
            slice_len: 1,
            slice_pos: 0,
            lag: 0.0,
            end_speed: 1.0,
            blend: 0.0,
            ending: false,
            fade_in: 1.0 / (0.003 * sr),
            fade_out: 1.0 / (0.006 * sr),
            rng: Noise::new(1),
            seed: 0,
            countdown: 0,
            last_step: None,
            count: 0,
        };
        b.reseed(1);
        b
    }

    pub fn reset(&mut self) {
        for b in self.buf.iter_mut() {
            b.fill(0.0);
        }
        self.w = 0;
        self.event = Event::None;
        self.left = 0;
        self.blend = 0.0;
        self.ending = false;
        self.last_step = None;
        let s = self.seed;
        self.reseed(s);
    }

    fn reseed(&mut self, seed: u32) {
        self.seed = seed;
        self.rng = Noise::new(hash(seed.wrapping_mul(7919).wrapping_add(17)));
        self.countdown = (0.25 * self.sr) as usize;
    }

    /// Start an event of `kind` lasting `len` samples; `r` (0..1) chooses
    /// the stretch depth, `slice` is the stutter slice.
    fn start(&mut self, kind: Event, len: usize, r: f32, slice: usize) {
        self.event = kind;
        self.ending = false;
        self.len = len.max(16);
        self.left = self.len;
        self.count += 1;
        match kind {
            Event::Stutter => {
                self.slice_len = slice.clamp((0.012 * self.sr) as usize, self.mask / 2);
                self.slice_start = self.w.wrapping_sub(self.slice_len) & self.mask;
                self.slice_pos = 0;
            }
            Event::Stretch => {
                self.lag = 0.0;
                self.end_speed = 0.55 - 0.4 * r;
            }
            _ => {}
        }
    }

    fn decide_grid(&mut self, c: &BreakCtl, step: i64, step_len: usize) {
        let base = hash(c.seed.wrapping_mul(0x9e37_79b9) ^ (step as u32).wrapping_mul(0x85eb_ca6b));
        let u = [hash01(base), hash01(base ^ 0x1111), hash01(base ^ 0x2222)];
        let pick = hash01(base ^ 0x3333);
        if u[0] < c.stutter {
            // Slices of a half, a quarter or an eighth of the step.
            let div = [2usize, 4, 4, 8][(pick * 4.0) as usize % 4];
            self.start(Event::Stutter, step_len, pick, step_len / div);
        } else if u[1] < c.stretch {
            self.start(Event::Stretch, step_len, pick, 0);
        } else if u[2] < c.drop {
            // A whole step, a half or a quarter.
            let part = [1.0, 0.5, 0.5, 0.25][(pick * 4.0) as usize % 4];
            self.start(Event::Drop, (step_len as f32 * part) as usize, pick, 0);
        }
    }

    fn decide_free(&mut self, c: &BreakCtl) {
        let sr = self.sr;
        let n = &mut self.rng;
        let (u0, u1, u2, pick) = (rand01(n), rand01(n), rand01(n), rand01(n));
        let gap = 0.08 + 0.5 * rand01(n);
        let slice = (sr * (0.025 + 0.12 * rand01(n))) as usize;
        let len = (sr * (0.05 + 0.35 * pick * pick)) as usize;
        if u0 < c.stutter * 0.8 {
            self.start(Event::Stutter, len * 2, pick, slice);
        } else if u1 < c.stretch * 0.6 {
            self.start(Event::Stretch, len * 2, pick, 0);
        } else if u2 < c.drop * 0.8 {
            self.start(Event::Drop, len, pick, 0);
        }
        let busy = if self.event == Event::None {
            0
        } else {
            self.len
        };
        self.countdown = (sr * gap) as usize + busy;
    }

    /// Process in place. `beat` is the song position (quarter notes) at the
    /// first sample and `beats_per_sample` its speed; the grid needs both.
    pub fn process(
        &mut self,
        c: &BreakCtl,
        beat: Option<f64>,
        beats_per_sample: f64,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        if self.seed != c.seed {
            self.reseed(c.seed);
        }
        let idle = !c.any() && self.event == Event::None;
        if idle {
            self.last_step = None;
        }
        let step_len = if c.grid_beats > 0.0 && beats_per_sample > 0.0 {
            ((c.grid_beats / beats_per_sample) as usize).max(32)
        } else {
            0
        };
        for i in 0..l.len() {
            let x = [l[i], r[i]];
            self.w = (self.w + 1) & self.mask;
            self.buf[0][self.w] = x[0];
            self.buf[1][self.w] = x[1];
            if idle {
                continue;
            }
            // Decisions, at grid steps or free.
            if step_len > 0 {
                if let Some(b) = beat {
                    let pos = b + beats_per_sample * i as f64;
                    let step = (pos / c.grid_beats).floor() as i64;
                    let crossed = self.last_step.is_some_and(|s| s != step);
                    self.last_step = Some(step);
                    if crossed && self.event == Event::None && c.any() {
                        self.decide_grid(c, step, step_len);
                    }
                }
            } else if self.event == Event::None && c.any() {
                if self.countdown == 0 {
                    self.decide_free(c);
                } else {
                    self.countdown -= 1;
                }
            }
            if self.event == Event::None {
                continue;
            }
            // The event's sound.
            let ev = match self.event {
                Event::None | Event::Drop => [0.0, 0.0],
                Event::Stutter => {
                    let k = (self.slice_start + self.slice_pos) & self.mask;
                    // A 2 ms window at each end of the slice.
                    let edge = (0.002 * self.sr).max(1.0);
                    let from_end = (self.slice_len - self.slice_pos) as f32;
                    let g = (self.slice_pos as f32 / edge).min(from_end / edge).min(1.0);
                    self.slice_pos += 1;
                    if self.slice_pos >= self.slice_len {
                        self.slice_pos = 0;
                    }
                    [self.buf[0][k] * g, self.buf[1][k] * g]
                }
                Event::Stretch => {
                    let t = 1.0 - self.left as f32 / self.len as f32;
                    let speed = 1.0 + (self.end_speed - 1.0) * (t * 1.6).min(1.0);
                    self.lag = (self.lag + 1.0 - speed).min((self.mask - 4) as f32);
                    let li = self.lag as usize;
                    let f = self.lag - li as f32;
                    let a = self.w.wrapping_sub(li) & self.mask;
                    let b = self.w.wrapping_sub(li + 1) & self.mask;
                    [
                        self.buf[0][a] + (self.buf[0][b] - self.buf[0][a]) * f,
                        self.buf[1][a] + (self.buf[1][b] - self.buf[1][a]) * f,
                    ]
                }
            };
            if !self.ending {
                self.blend = (self.blend + self.fade_in).min(1.0);
                self.left = self.left.saturating_sub(1);
                if self.left == 0 {
                    self.ending = true;
                }
            } else {
                // Back to live, the event still sounding under the fade.
                self.blend = (self.blend - self.fade_out).max(0.0);
                if self.blend == 0.0 {
                    self.event = Event::None;
                    self.ending = false;
                }
            }
            l[i] = x[0] + (ev[0] - x[0]) * self.blend;
            r[i] = x[1] + (ev[1] - x[1]) * self.blend;
        }
    }
}

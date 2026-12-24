//! De-click, de-crackle and de-clip on a short look-ahead (`AHEAD`
//! samples). Each channel keeps a ring of the newest input; damaged runs
//! are found as they arrive and redrawn, by a cubic through two good
//! samples on each side, before they leave the ring.
//!
//! Clicks: the second difference of the signal (it rises sharply at a
//! click and stays small on music) above a multiple of its own running
//! level. A detected run longer than the longest click is a transient in
//! the music and is left alone.
//!
//! Clipping: two or more samples in a row at or above the clip level with
//! the same sign. The cubic through the slopes on each side draws the
//! peak again (above the clip level: the output may go over 0 dBFS).

/// The look-ahead in samples (part of the plugin's latency).
pub const AHEAD: usize = 256;
const RING: usize = 512;
const MASK: usize = RING - 1;
const QUEUE: usize = 16;

/// What the detectors are set to, worked out once per block.
#[derive(Clone, Copy, Debug, Default)]
pub struct Settings {
    /// Threshold over the running level (0: off) and longest run.
    pub click_t: f32,
    pub click_max: usize,
    pub crackle_t: f32,
    pub crackle_max: usize,
    /// The clip level as a gain (0: off) and the longest run.
    pub clip: f32,
    pub clip_max: usize,
}

impl Settings {
    pub fn new(sr: f32, declick: f32, decrackle: f32, declip: bool, clip_db: f32) -> Self {
        let ms = |m: f32| ((m * 0.001 * sr) as usize).clamp(2, AHEAD / 2 - 8);
        Settings {
            click_t: if declick > 0.0 {
                14.0 - 0.09 * declick.min(100.0)
            } else {
                0.0
            },
            click_max: ms(2.0),
            crackle_t: if decrackle > 0.0 {
                8.0 - 0.05 * decrackle.min(100.0)
            } else {
                0.0
            },
            crackle_max: ms(0.25),
            clip: if declip {
                10f32.powf(clip_db / 20.0) * 0.9995
            } else {
                0.0
            },
            clip_max: ms(2.5),
        }
    }

    pub fn active(&self) -> bool {
        self.click_t > 0.0 || self.crackle_t > 0.0 || self.clip > 0.0
    }
}

/// One detector's open run: (first, last) detection.
#[derive(Clone, Copy, Debug, Default)]
struct Run {
    open: bool,
    first: u64,
    last: u64,
}

pub struct Restorer {
    buf: [f32; RING],
    n: u64,
    bg: f32,
    bg_a: f32,
    click: Run,
    crackle: Run,
    clip_run: Option<(u64, f32)>,
    clip_long: bool,
    queue: [(u64, u64, bool); QUEUE],
    queued: usize,
    /// Repairs done (for the display).
    pub clicks: u32,
    pub clips: u32,
    /// Every click redrawn, (first, last) input sample, when set (NIRUDAW's
    /// REMOVE CLICKS shows and can skip each one). None in the plugin,
    /// which never allocates on the audio thread.
    pub log: Option<Vec<(u64, u64)>>,
}

impl Restorer {
    pub fn new(sr: f32) -> Self {
        Restorer {
            buf: [0.0; RING],
            n: 0,
            bg: 0.0,
            bg_a: 1.0 - (-1.0 / (0.005 * sr)).exp(),
            click: Run::default(),
            crackle: Run::default(),
            clip_run: None,
            clip_long: false,
            queue: [(0, 0, false); QUEUE],
            queued: 0,
            clicks: 0,
            clips: 0,
            log: None,
        }
    }

    pub fn reset(&mut self) {
        self.buf = [0.0; RING];
        self.n = 0;
        self.bg = 0.0;
        self.click = Run::default();
        self.crackle = Run::default();
        self.clip_run = None;
        self.clip_long = false;
        self.queued = 0;
    }

    #[inline]
    fn at(&self, i: u64) -> f32 {
        self.buf[i as usize & MASK]
    }

    /// Push one sample, get the one `AHEAD` samples older.
    #[inline]
    pub fn push(&mut self, x: f32, s: &Settings) -> f32 {
        let i = self.n;
        self.buf[i as usize & MASK] = x;
        self.n += 1;
        if s.active() {
            self.detect(i, x, s);
        } else {
            self.click.open = false;
            self.crackle.open = false;
            self.clip_run = None;
        }
        if self.n > AHEAD as u64 {
            self.at(self.n - 1 - AHEAD as u64)
        } else {
            0.0
        }
    }

    fn detect(&mut self, i: u64, x: f32, s: &Settings) {
        // Clipping.
        if s.clip > 0.0 {
            let hot = x.abs() >= s.clip;
            match self.clip_run {
                Some((start, sign)) if hot && x.signum() == sign && !self.clip_long => {
                    if i - start >= s.clip_max as u64 {
                        self.clip_long = true;
                        self.clip_run = None;
                    }
                }
                _ => {
                    if let Some((start, _)) = self.clip_run.take() {
                        if i - start >= 2 {
                            self.enqueue(start, i - 1, true);
                            self.clips = self.clips.wrapping_add(1);
                        }
                    }
                    if hot && !self.clip_long {
                        self.clip_run = Some((i, x.signum()));
                    } else if !hot {
                        self.clip_long = false;
                    }
                }
            }
        }
        // Clicks and crackle.
        if (s.click_t > 0.0 || s.crackle_t > 0.0) && i >= 2 {
            let d = (x - 2.0 * self.at(i - 1) + self.at(i - 2)).abs();
            let floor = 1e-4;
            for (t, max, crackle) in [
                (s.click_t, s.click_max, false),
                (s.crackle_t, s.crackle_max, true),
            ] {
                if t <= 0.0 {
                    continue;
                }
                let over = d > t * self.bg + floor;
                let run = if crackle { self.crackle } else { self.click };
                let run = self.step(run, i, over, max);
                if crackle {
                    self.crackle = run;
                } else {
                    self.click = run;
                }
            }
            // The running level follows the signal always, but a spike
            // counts for no more than twice the level (so a click does not
            // hide the next, and a loud passage after a quiet one is
            // learned within milliseconds).
            self.bg += self.bg_a * (d.min(2.0 * self.bg + floor) - self.bg);
        }
        self.flush(i);
    }

    /// Advance one detector's run; a run that closed short enough is queued.
    fn step(&mut self, mut run: Run, i: u64, over: bool, max: usize) -> Run {
        if over {
            if !run.open {
                run = Run {
                    open: true,
                    first: i,
                    last: i,
                };
            } else {
                run.last = i;
            }
            if run.last.saturating_sub(run.first) > max as u64 + 2 {
                // A transient, not a click: wait until it ends.
                run.first = u64::MAX / 2;
            }
        } else if run.open && i > run.last + 3 {
            run.open = false;
            if run.first < u64::MAX / 2 {
                // A click at c lifts the second difference at c, c+1, c+2.
                let s = run.first.saturating_sub(1);
                let e = run.last.saturating_sub(2).max(run.first) + 1;
                self.enqueue(s, e, false);
                self.clicks = self.clicks.wrapping_add(1);
            }
        }
        run
    }

    fn enqueue(&mut self, s: u64, e: u64, clip: bool) {
        if self.queued < QUEUE {
            self.queue[self.queued] = (s, e, clip);
            self.queued += 1;
        }
    }

    /// Redraw every queued run whose right-hand neighbours have arrived.
    fn flush(&mut self, newest: u64) {
        let oldest = (self.n).saturating_sub(AHEAD as u64);
        let mut k = 0;
        while k < self.queued {
            let (s, e, clip) = self.queue[k];
            if e + 2 <= newest {
                if s >= oldest + 2 && s >= 2 {
                    self.redraw(s, e, clip);
                }
                self.queued -= 1;
                self.queue[k] = self.queue[self.queued];
            } else {
                k += 1;
            }
        }
    }

    /// Replace samples s..=e by the cubic through s-2, s-1, e+1, e+2. A
    /// clipped run only grows (never below the flat top), at most 12 dB.
    fn redraw(&mut self, s: u64, e: u64, clip: bool) {
        if !clip {
            if let Some(l) = self.log.as_mut() {
                l.push((s, e));
            }
        }
        let xs = [-2.0f64, -1.0, (e - s + 1) as f64, (e - s + 2) as f64];
        let ys = [
            self.at(s - 2) as f64,
            self.at(s - 1) as f64,
            self.at(e + 1) as f64,
            self.at(e + 2) as f64,
        ];
        for k in 0..=(e - s) {
            let t = k as f64;
            let mut y = 0.0;
            for a in 0..4 {
                let mut w = 1.0;
                for b in 0..4 {
                    if a != b {
                        w *= (t - xs[b]) / (xs[a] - xs[b]);
                    }
                }
                y += w * ys[a];
            }
            let idx = (s + k) as usize & MASK;
            let old = self.buf[idx];
            let y = y as f32;
            self.buf[idx] = if clip {
                old.signum() * y.abs().clamp(old.abs(), 4.0 * old.abs())
            } else {
                y
            };
        }
    }
}

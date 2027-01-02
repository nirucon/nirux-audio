//! Finding each hit or note in a recording as it comes in.
//!
//! The signal is cut into 1 ms blocks; the envelope is the loudest block
//! peak of the last 12 ms (so a low note's own waveform never looks like
//! a rise). The noise floor follows the quiet blocks (down at once, up by
//! 3 dB a second, so a long sound does not raise it). Two ways:
//!
//! * [`Mode::Hits`] (percussion): a hit starts where the envelope is at
//!   least 18 dB over the floor and has risen 5 dB within 5 ms. This is
//!   watched twice: on the signal as it is (a hit out of silence) and on
//!   a pre-emphasised copy (`x[n] - 0.9 x[n-1]`, the lows 20 dB down), so
//!   the attack of a new hit shows while the last one still rings low. A
//!   new hit may start 60 ms after the last one.
//! * [`Mode::Notes`] (pitched notes, drones): a note starts where the
//!   envelope passes 18 dB over the floor after at least 120 ms of quiet
//!   (under 10 dB over the floor); vibrato, a slow LFO or a swell never
//!   start a second one.
//!
//! The onset is given as the first block of the rise: the exact attack is
//! found later ([`super::process`]), in the audio around it.

/// How sounds are told apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Hits,
    Notes,
}

/// Over the floor to count as a sound (dB).
pub const OVER_FLOOR_DB: f32 = 18.0;
/// The rise a hit needs within `RISE_MS` (dB).
pub const RISE_DB: f32 = 5.0;
const RISE_MS: usize = 5;
/// The envelope holds a block's peak this long (ms).
const HOLD_MS: usize = 12;
/// The shortest time between two hits (ms).
pub const MIN_GAP_MS: usize = 60;
/// Quiet before a new note (ms) and what counts as quiet (dB over floor).
pub const QUIET_MS: usize = 120;
pub const QUIET_DB: f32 = 10.0;
/// The floor never goes under this (dBFS): digital silence is not a floor.
pub const FLOOR_MIN_DB: f32 = -90.0;
/// The pre-emphasis of the second watch.
const EMPHASIS: f32 = 0.9;

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// One watched signal: its block peaks, envelope and floor.
struct Track {
    /// Block peaks (dB) and the envelope, newest last.
    raw: Vec<f32>,
    env: Vec<f32>,
    floor_db: f32,
    floor_init: bool,
    keep: usize,
}

impl Track {
    fn new(keep: usize) -> Track {
        Track {
            raw: Vec::with_capacity(64),
            env: Vec::with_capacity(64),
            floor_db: FLOOR_MIN_DB,
            floor_init: false,
            keep,
        }
    }

    /// Take a block peak (dB); returns the envelope.
    fn push(&mut self, peak_db: f32, dt: f32) -> f32 {
        self.raw.push(peak_db);
        let hold = HOLD_MS.min(self.raw.len());
        let level = self.raw[self.raw.len() - hold..]
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        if !self.floor_init {
            if self.env.len() >= 20 {
                let mut h = self.env.clone();
                h.sort_by(f32::total_cmp);
                self.floor_db = h[h.len() / 4].max(FLOOR_MIN_DB);
                self.floor_init = true;
            }
        } else if level < self.floor_db {
            self.floor_db = level.max(FLOOR_MIN_DB);
        } else if level < self.floor_db + QUIET_DB {
            self.floor_db += 3.0 * dt;
        }
        level
    }

    /// After `push`: keep the envelope and trim the history.
    fn done(&mut self, level: f32) {
        self.env.push(level);
        for v in [&mut self.env, &mut self.raw] {
            if v.len() > self.keep * 2 {
                let cut = v.len() - self.keep;
                v.drain(..cut);
            }
        }
    }

    /// A hit's rise at this block: how many blocks back it began.
    fn rise(&self, level: f32) -> Option<usize> {
        if !self.floor_init || level - self.floor_db < OVER_FLOOR_DB {
            return None;
        }
        let back = if self.env.len() >= RISE_MS {
            self.env[self.env.len() - RISE_MS]
        } else {
            self.floor_db
        };
        if level - back < RISE_DB {
            return None;
        }
        // The first recent block clearly over what was there before.
        let n = self.raw.len();
        let look = (RISE_MS + 1).min(n);
        let k = (n - look..n)
            .find(|&i| self.raw[i] >= back + RISE_DB * 0.5)
            .unwrap_or(n - 1);
        Some(n - 1 - k)
    }
}

/// The streaming detector.
pub struct Detector {
    rate: f32,
    mode: Mode,
    block: usize,
    /// Frames seen (this pass), and the block being filled.
    seen: usize,
    acc: f32,
    acc_e: f32,
    acc_n: usize,
    last: f32,
    plain: Track,
    emph: Track,
    /// Blocks since the last onset, and blocks of quiet in a row.
    since: usize,
    quiet: usize,
    /// Added to every position given out (where the pass starts in the
    /// session's recording).
    pub offset: usize,
}

impl Detector {
    pub fn new(rate: f32, mode: Mode) -> Detector {
        let block = ((rate / 1000.0).round() as usize).max(1);
        // Notes look back up to 1.5 s for a swell's start.
        let keep = if mode == Mode::Notes { 1500 } else { 32 };
        Detector {
            rate,
            mode,
            block,
            seen: 0,
            acc: 0.0,
            acc_e: 0.0,
            acc_n: 0,
            last: 0.0,
            plain: Track::new(keep),
            emph: Track::new(keep),
            since: usize::MAX / 2,
            quiet: QUIET_MS,
            offset: 0,
        }
    }

    pub fn rate(&self) -> f32 {
        self.rate
    }

    /// The noise floor as the detector sees it (dBFS).
    pub fn floor_db(&self) -> f32 {
        self.plain.floor_db
    }

    /// Feed mono samples; returns the onsets found (positions in frames,
    /// plus `offset`).
    pub fn feed(&mut self, x: &[f32]) -> Vec<usize> {
        let mut out = Vec::new();
        for &v in x {
            let v = if v.is_finite() { v } else { 0.0 };
            let e = v - EMPHASIS * self.last;
            self.last = v;
            self.acc = self.acc.max(v.abs());
            self.acc_e = self.acc_e.max(e.abs());
            self.acc_n += 1;
            self.seen += 1;
            if self.acc_n == self.block {
                let (p, pe) = (db(self.acc), db(self.acc_e));
                let block_start = self.seen - self.block;
                self.acc = 0.0;
                self.acc_e = 0.0;
                self.acc_n = 0;
                if let Some(at) = self.step(p, pe, block_start) {
                    out.push(at + self.offset);
                }
            }
        }
        out
    }

    /// One block's peaks (dB), plain and emphasised: maybe an onset (the
    /// block start where it began).
    fn step(&mut self, p: f32, pe: f32, block_start: usize) -> Option<usize> {
        let dt = self.block as f32 / self.rate;
        let level = self.plain.push(p, dt);
        let level_e = self.emph.push(pe, dt);
        let over = level - self.plain.floor_db;
        let mut found = None;
        self.since = self.since.saturating_add(1);
        match self.mode {
            Mode::Hits => {
                if self.since >= MIN_GAP_MS {
                    let back = match (self.plain.rise(level), self.emph.rise(level_e)) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    };
                    if let Some(k) = back {
                        found = Some(block_start.saturating_sub(k * self.block));
                        self.since = 0;
                    }
                }
            }
            Mode::Notes => {
                if self.plain.floor_init && over >= OVER_FLOOR_DB && self.quiet >= QUIET_MS {
                    // Back to where it left the floor (a swell).
                    let mut k = 0;
                    for h in self.plain.raw.iter().rev().skip(1) {
                        if *h - self.plain.floor_db < 6.0 {
                            break;
                        }
                        k += 1;
                    }
                    found = Some(block_start.saturating_sub(k * self.block));
                    self.since = 0;
                    self.quiet = 0;
                }
                if over < QUIET_DB {
                    self.quiet = self.quiet.saturating_add(1);
                } else {
                    self.quiet = 0;
                }
            }
        }
        self.plain.done(level);
        self.emph.done(level_e);
        found
    }
}

/// All onsets of a whole recording (a test and a second look).
pub fn onsets(x: &[f32], rate: f32, mode: Mode) -> Vec<usize> {
    let mut d = Detector::new(rate, mode);
    d.feed(x)
}

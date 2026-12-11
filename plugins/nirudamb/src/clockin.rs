//! Following MIDI clock (the standalone app): the song position and tempo
//! for each audio block, from clock ticks (24 a quarter note), Start,
//! Continue, Stop and Song Position Pointer.
//!
//! The position is never read off the tick count alone (it would stand
//! still between ticks and jump at each one, so a block could repeat the
//! last one's beats). A line through the last tick at the smoothed tick
//! period says where the clock is at a block's start, and the position
//! handed to the engine runs on from the last block's end without a gap
//! or a step back: the tempo for the block is nudged (a few percent at
//! most) to close the distance to the line. Only Start, Continue and a
//! large step forward place it anew.

/// Ticks per quarter note.
const PPQ: f64 = 24.0;
/// Further than this from the clock (quarter notes, ahead of it) the
/// position is placed anew instead of chased.
const JUMP_BEATS: f64 = 0.25;
/// The distance is closed over about this long (seconds).
const CHASE_S: f64 = 0.2;
/// The block's tempo moves at most this much from the clock's.
const MAX_NUDGE: f64 = 0.08;

#[derive(Clone, Debug, Default)]
pub struct ClockIn {
    /// The song position (ticks) the next clock tick stands for.
    next_tick: u64,
    /// The last tick's position and time, once one came since Start or
    /// Continue.
    last_tick: Option<(u64, u64)>,
    /// The last tick's time, for the tempo (also while stopped).
    last_ns: u64,
    /// Smoothed time between ticks.
    period_ns: f64,
    running: bool,
    /// Quarter notes at the next block's start, once placed.
    pos: Option<f64>,
    /// Where the position was last placed.
    placed: f64,
}

impl ClockIn {
    pub fn new() -> Self {
        Self::default()
    }

    /// A MIDI realtime or system common message (`data[0]` the status)
    /// received at `t_ns` (CLOCK_MONOTONIC). Others are ignored. True when
    /// it was a clock message.
    pub fn message(&mut self, data: [u8; 3], t_ns: u64) -> bool {
        match data[0] {
            0xf8 => {
                if self.last_ns > 0 && t_ns > self.last_ns {
                    let d = (t_ns - self.last_ns) as f64;
                    // A tick more than 0.2 s after the last (under 12.5
                    // BPM) starts the tempo afresh.
                    if d < 2e8 {
                        self.period_ns = if self.period_ns <= 0.0 {
                            d
                        } else {
                            // Smoothed over about a beat.
                            self.period_ns + (d - self.period_ns) * 0.08
                        };
                    }
                }
                self.last_ns = t_ns;
                if self.running {
                    self.last_tick = Some((self.next_tick, t_ns));
                    self.next_tick += 1;
                }
            }
            0xfa => {
                self.running = true;
                self.next_tick = 0;
                self.last_tick = None;
                self.pos = None;
            }
            0xfb => {
                self.running = true;
                self.last_tick = None;
                self.pos = None;
            }
            0xfc => {
                self.running = false;
                self.last_tick = None;
                self.pos = None;
            }
            0xf2 => {
                // Sixteenth notes (six ticks each), only while stopped.
                if !self.running {
                    let spp = data[1] as u64 & 0x7f | (data[2] as u64 & 0x7f) << 7;
                    self.next_tick = spp * 6;
                }
            }
            _ => return false,
        }
        true
    }

    /// The clock's tempo (BPM), 0 before two ticks came.
    pub fn bpm(&self) -> f64 {
        if self.period_ns > 0.0 {
            60e9 / (PPQ * self.period_ns)
        } else {
            0.0
        }
    }

    pub fn running(&self) -> bool {
        self.running
    }

    /// The last tick's time (0: none yet).
    pub fn last_ns(&self) -> u64 {
        self.last_ns
    }

    /// Where the clock stands at `t_ns` (quarter notes) at `bpm`: along
    /// the line through the last tick, at most a tick past it.
    fn at(&self, t_ns: u64, bpm: f64) -> Option<f64> {
        let (tick, at) = self.last_tick?;
        let period = 60e9 / (PPQ * bpm);
        let d = (t_ns as f64 - at as f64) / period;
        Some((tick as f64 + d.clamp(-2.0, 1.0)) / PPQ)
    }

    /// The position (quarter notes) and tempo for a block of `n` samples
    /// at `sr` that starts at `t0_ns`, or None while the clock is not
    /// playing (stopped, or no tick since Start). The next block starts
    /// exactly where this one ends. `fallback_bpm` is the tempo until
    /// two ticks have come (a clock that only ticks once it starts).
    pub fn block(
        &mut self,
        t0_ns: u64,
        n: usize,
        sr: f32,
        fallback_bpm: f64,
    ) -> Option<(f64, f64)> {
        if !self.running {
            return None;
        }
        let bpm = match self.bpm() {
            b if b > 0.0 => b,
            _ => fallback_bpm.max(1.0),
        };
        let m = self.at(t0_ns, bpm)?;
        let pos = match self.pos {
            Some(p) if m - p <= JUMP_BEATS => p,
            _ => {
                self.placed = m;
                m
            }
        };
        // In the first beat after placing (the tempo may only just be
        // known) the line is chased harder.
        let settling = pos < self.placed + 1.0;
        let (chase_s, max) = if settling {
            (CHASE_S * 0.25, 0.5)
        } else {
            (CHASE_S, MAX_NUDGE)
        };
        let chase = bpm / 60.0 * chase_s;
        let nudge = ((m - pos) / chase).clamp(-max, max);
        let tempo = bpm * (1.0 + nudge);
        self.pos = Some(pos + n as f64 * tempo / 60.0 / sr as f64);
        Some((pos, tempo))
    }
}

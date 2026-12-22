//! Polling worker threads that rest when nothing happens.
//!
//! The plugins' loader and studio threads talk to the audio thread through
//! atomics, so they look for work on a short period. While a plugin sits
//! unused (most of a session) that short period is only wakeups: after a
//! quiet spell the period grows to `rest`, and the first sign of work
//! brings it back.

use std::time::{Duration, Instant};

/// How long a worker stays quick after its last work.
pub const QUIET: Duration = Duration::from_secs(2);
/// The period of a resting worker (well inside every ring a worker reads).
pub const REST: Duration = Duration::from_millis(100);

/// The sleep of a polling loop: `quick` while busy, `REST` when quiet.
pub struct Backoff {
    quick: Duration,
    last_work: Instant,
}

impl Backoff {
    pub fn new(quick: Duration) -> Backoff {
        Backoff {
            quick,
            last_work: Instant::now(),
        }
    }

    /// The pause after one pass (`busy`: the pass did or expects work).
    pub fn period(&mut self, busy: bool) -> Duration {
        let now = Instant::now();
        if busy {
            self.last_work = now;
        }
        if now.duration_since(self.last_work) < QUIET {
            self.quick
        } else {
            REST.max(self.quick)
        }
    }

    /// Sleep after one pass.
    pub fn pause(&mut self, busy: bool) {
        std::thread::sleep(self.period(busy));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_worker_rests_and_work_wakes_it() {
        let mut b = Backoff::new(Duration::from_millis(15));
        assert_eq!(b.period(false), Duration::from_millis(15));
        b.last_work = Instant::now() - QUIET - Duration::from_millis(1);
        assert_eq!(b.period(false), REST);
        assert_eq!(b.period(true), Duration::from_millis(15));
        assert_eq!(b.period(false), Duration::from_millis(15));
    }
}

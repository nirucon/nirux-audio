//! Offline renders and loader threads (1.6.3).
//!
//! Many plugins build what they play (samples, impulse responses, models,
//! renders) on a loader thread, and the audio thread takes the result when
//! it is there. In real time that is right: the audio thread never waits.
//! Rendering offline there is no deadline, and taking the result whenever
//! the loader happens to finish makes two renders of the same project
//! differ. So a loader marks what it has finished with in a [`Settled`],
//! and the audio thread, offline only, waits for it with [`wait`].
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How long an offline render waits for a loader at most: a stuck disk or
/// a loader that died never hangs the host.
pub const LIMIT: Duration = Duration::from_secs(30);

/// How long the audio thread naps between looks.
const NAP: Duration = Duration::from_micros(500);

/// "Nothing finished yet."
pub const NONE: u64 = u64::MAX;

/// What a loader has finished with: a strings generation or a
/// fingerprint of the settings, every result for it handed over.
#[derive(Debug)]
pub struct Settled(AtomicU64);

impl Default for Settled {
    fn default() -> Self {
        Settled(AtomicU64::new(NONE))
    }
}

impl Settled {
    pub fn new() -> Self {
        Self::default()
    }
    /// The loader: everything for `v` is handed over.
    pub fn mark(&self, v: u64) {
        self.0.store(v.min(NONE - 1), Ordering::Release);
    }
    /// Back to "nothing finished" (a loader starting again).
    pub fn clear(&self) {
        self.0.store(NONE, Ordering::Release);
    }
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
    /// Whether everything for `v` is handed over.
    pub fn is(&self, v: u64) -> bool {
        self.get() == v.min(NONE - 1)
    }
}

/// Wait until `ready` (at most `limit`); whether it became ready. Never
/// call this on a real-time render: offline only.
pub fn wait_for(limit: Duration, mut ready: impl FnMut() -> bool) -> bool {
    if ready() {
        return true;
    }
    let t = Instant::now();
    while t.elapsed() < limit {
        std::thread::sleep(NAP);
        if ready() {
            return true;
        }
    }
    false
}

/// [`wait_for`] with [`LIMIT`].
pub fn wait(ready: impl FnMut() -> bool) -> bool {
    wait_for(LIMIT, ready)
}

/// A fingerprint of values (FNV-1a over their bits), allocation free.
#[derive(Clone, Copy, Debug)]
pub struct Print(u64);

impl Default for Print {
    fn default() -> Self {
        Print(0xcbf2_9ce4_8422_2325)
    }
}

impl Print {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn u64(mut self, x: u64) -> Self {
        self.0 ^= x;
        self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        self
    }
    pub fn f32(self, x: f32) -> Self {
        self.u64(x.to_bits() as u64)
    }
    pub fn done(self) -> u64 {
        self.0.min(NONE - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_wait_ends_when_the_loader_marks_or_at_the_limit() {
        let s = Arc::new(Settled::new());
        assert!(!s.is(3));
        let s2 = s.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            s2.mark(3);
        });
        assert!(wait(|| s.is(3)));
        t.join().unwrap();
        let t0 = Instant::now();
        assert!(!wait_for(Duration::from_millis(10), || s.is(4)));
        assert!(t0.elapsed() >= Duration::from_millis(10));
        // The "nothing yet" mark is never a value.
        s.mark(NONE);
        assert!(s.is(NONE) && s.get() == NONE - 1);
    }
}

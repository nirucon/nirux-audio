//! The one counter every network call (an HTTP request through curl, an
//! AGENT CLI run) goes through. Tests read it to prove that a module that
//! is off or on MANUAL never reaches the network.
use std::sync::atomic::{AtomicUsize, Ordering};

static CALLS: AtomicUsize = AtomicUsize::new(0);

/// Count one call that may leave the machine. Call it right before the
/// process (curl, an agent CLI) is started.
pub fn note_call() {
    CALLS.fetch_add(1, Ordering::SeqCst);
}

/// How many calls this process has made.
pub fn calls() -> usize {
    CALLS.load(Ordering::SeqCst)
}

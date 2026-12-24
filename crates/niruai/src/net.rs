//! The one counter every network call (an HTTP request through curl, an
//! AGENT CLI run) goes through. Tests read it to prove that a module that
//! is off or on MANUAL never reaches the network.
use std::sync::atomic::{AtomicUsize, Ordering};

static CALLS: AtomicUsize = AtomicUsize::new(0);

/// Count one call that may leave the machine. Call it right before the
/// process (curl, an agent CLI) is started.
pub fn note_call() {
    CALLS.fetch_add(1, Ordering::SeqCst);
    HERE.with(|h| h.set(h.get() + 1));
}

thread_local! {
    static HERE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many calls this thread has made (tests running side by side do
/// not see each other's calls).
pub fn calls_here() -> usize {
    HERE.with(|h| h.get())
}

/// How many calls this process has made.
pub fn calls() -> usize {
    CALLS.load(Ordering::SeqCst)
}

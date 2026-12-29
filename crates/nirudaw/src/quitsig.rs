//! 1.12.1 quit: the session ending (logout, shutdown, `kill`) reaches
//! NIRUDAW as SIGTERM (logind and systemd send it to every process of the
//! session, the window and the engine alike), SIGHUP (the terminal went)
//! or SIGINT (Ctrl+C). Neither process shows a dialog then: the window
//! asks the engine to save and stop, the engine saves the project (it
//! always has a folder) and stops cleanly, and both say so in their log.
//!
//! The handler only sets a flag; the main loops look at it after every
//! poll (the signal wakes the poll: no `SA_RESTART`).
use std::sync::atomic::{AtomicI32, Ordering};

/// The signal caught (0: none).
static CAUGHT: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_signal(sig: libc::c_int) {
    // Async-signal-safe: one atomic store.
    CAUGHT.store(sig, Ordering::SeqCst);
}

/// Catch SIGTERM, SIGHUP and SIGINT (see the module).
pub fn install() {
    for sig in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        // SAFETY: a zeroed sigaction with a plain handler that only
        // stores to an atomic; no SA_RESTART so a blocked poll returns.
        unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
            libc::sigemptyset(&mut sa.sa_mask);
            sa.sa_flags = 0;
            libc::sigaction(sig, &sa, std::ptr::null_mut());
        }
    }
}

/// The signal that asked this process to stop, if one did.
pub fn caught() -> Option<i32> {
    match CAUGHT.load(Ordering::SeqCst) {
        0 => None,
        s => Some(s),
    }
}

/// A signal's name for the log.
pub fn name(sig: i32) -> &'static str {
    match sig {
        libc::SIGTERM => "SIGTERM",
        libc::SIGHUP => "SIGHUP",
        libc::SIGINT => "SIGINT",
        _ => "a signal",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caught_signal_is_named() {
        assert_eq!(name(libc::SIGTERM), "SIGTERM");
        assert_eq!(name(libc::SIGHUP), "SIGHUP");
        assert_eq!(name(0), "a signal");
    }
}

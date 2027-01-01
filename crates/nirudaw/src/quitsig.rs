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

/// 1.16.2 quit fix: a stopping engine always exits. [`Watchdog::arm`]
/// starts a thread that ends the process (`_exit`) when the stage it
/// guards takes longer than `limit`; dropping the watchdog ends the
/// thread. `before_exit` runs first (studio mode gets its buffer back);
/// it must be quick.
pub struct Watchdog {
    _done: std::sync::mpsc::Sender<()>,
}

/// The exit code of an engine its watchdog ended.
pub const WATCHDOG_EXIT: i32 = 3;

impl Watchdog {
    pub fn arm(
        limit: std::time::Duration,
        stage: &'static str,
        before_exit: impl FnOnce() + Send + 'static,
    ) -> Watchdog {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let _ = std::thread::Builder::new()
            .name("nirudaw-quitdog".into())
            .spawn(move || {
                if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(limit) {
                    eprintln!(
                        "nirudaw engine: still {stage} after {} s; exiting now",
                        limit.as_secs_f32()
                    );
                    before_exit();
                    // SAFETY: ends the process at once: no destructor may
                    // wait on the stuck stage.
                    unsafe { libc::_exit(WATCHDOG_EXIT) };
                }
            });
        Watchdog { _done: tx }
    }
}

#[cfg(test)]
mod dog_tests {
    use super::*;

    #[test]
    fn a_dropped_watchdog_never_fires() {
        for _ in 0..20 {
            let w = Watchdog::arm(std::time::Duration::from_millis(50), "testing", || {});
            drop(w);
        }
        // Past every limit: the test process is still here.
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

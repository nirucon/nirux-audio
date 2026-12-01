//! The helper's run loop on its main thread: file descriptor handlers and
//! timers that plugin GUIs register (VST3 `IRunLoop`, CLAP `timer-support`
//! and `posix-fd-support`). The serve loop polls [`poll_fds`] together with
//! its own descriptors, sleeps at most [`next_timeout_ms`] and calls
//! [`dispatch`].
use crate::shm::mono_ns;
use clap_sys::plugin::clap_plugin;
use std::cell::RefCell;
use vst3::ComPtr;
use vst3::Steinberg::Linux::{
    IEventHandler, IEventHandlerTrait, ITimerHandler, ITimerHandlerTrait,
};

#[derive(Clone)]
pub enum Callback {
    ClapTimer(*const clap_plugin, u32),
    ClapFd(*const clap_plugin),
    Vst3Timer(ComPtr<ITimerHandler>),
    Vst3Fd(ComPtr<IEventHandler>),
}

impl Callback {
    /// The object a handler belongs to (to unregister by it).
    pub fn key(&self) -> usize {
        match self {
            Callback::ClapTimer(p, _) | Callback::ClapFd(p) => *p as usize,
            Callback::Vst3Timer(t) => t.as_ptr() as usize,
            Callback::Vst3Fd(h) => h.as_ptr() as usize,
        }
    }
}

struct Timer {
    id: u32,
    period_ns: u64,
    next: u64,
    cb: Callback,
}

struct Fd {
    fd: i32,
    events: i16,
    cb: Callback,
}

#[derive(Default)]
struct RunLoop {
    timers: Vec<Timer>,
    fds: Vec<Fd>,
    next_id: u32,
}

thread_local! {
    static RL: RefCell<RunLoop> = RefCell::new(RunLoop::default());
}

/// A periodic timer; returns its id.
pub fn add_timer(period_ms: u64, make: impl FnOnce(u32) -> Callback) -> u32 {
    RL.with(|rl| {
        let mut rl = rl.borrow_mut();
        rl.next_id = rl.next_id.wrapping_add(1).max(1);
        let id = rl.next_id;
        let cb = make(id);
        let period_ns = period_ms.clamp(1, 60_000) * 1_000_000;
        rl.timers.push(Timer {
            id,
            period_ns,
            next: mono_ns() + period_ns,
            cb,
        });
        id
    })
}

pub fn remove_timer_id(id: u32) -> bool {
    RL.with(|rl| {
        let mut rl = rl.borrow_mut();
        let n = rl.timers.len();
        rl.timers.retain(|t| t.id != id);
        rl.timers.len() != n
    })
}

/// Remove every timer whose callback belongs to `key`.
pub fn remove_timers_of(key: usize) -> bool {
    RL.with(|rl| {
        let mut rl = rl.borrow_mut();
        let n = rl.timers.len();
        rl.timers.retain(|t| t.cb.key() != key);
        rl.timers.len() != n
    })
}

/// Watch `fd` (poll events) for a handler; replaces an earlier entry.
pub fn add_fd(fd: i32, events: i16, cb: Callback) {
    RL.with(|rl| {
        let mut rl = rl.borrow_mut();
        let key = cb.key();
        rl.fds.retain(|f| !(f.fd == fd && f.cb.key() == key));
        rl.fds.push(Fd { fd, events, cb });
    })
}

pub fn modify_fd(fd: i32, key: usize, events: i16) -> bool {
    RL.with(|rl| {
        let mut rl = rl.borrow_mut();
        let mut found = false;
        for f in rl.fds.iter_mut() {
            if f.fd == fd && f.cb.key() == key {
                f.events = events;
                found = true;
            }
        }
        found
    })
}

/// Remove watches by fd (any handler of `key`) or, with `fd < 0`, every
/// watch of `key`.
pub fn remove_fd(fd: i32, key: usize) -> bool {
    RL.with(|rl| {
        let mut rl = rl.borrow_mut();
        let n = rl.fds.len();
        rl.fds
            .retain(|f| !(f.cb.key() == key && (fd < 0 || f.fd == fd)));
        rl.fds.len() != n
    })
}

/// Drop everything (the plugin is going away).
pub fn clear() {
    RL.with(|rl| {
        let mut rl = rl.borrow_mut();
        rl.timers.clear();
        rl.fds.clear();
    })
}

pub fn poll_fds() -> Vec<(i32, i16)> {
    RL.with(|rl| rl.borrow().fds.iter().map(|f| (f.fd, f.events)).collect())
}

/// Milliseconds until the next timer (None without timers).
pub fn next_timeout_ms() -> Option<i32> {
    RL.with(|rl| {
        let rl = rl.borrow();
        let now = mono_ns();
        rl.timers
            .iter()
            .map(|t| t.next.saturating_sub(now).div_ceil(1_000_000) as i32)
            .min()
    })
}

fn clap_fd_flags(revents: i16) -> u32 {
    use clap_sys::ext::posix_fd_support::*;
    let mut f = 0;
    if revents & libc::POLLIN != 0 {
        f |= CLAP_POSIX_FD_READ;
    }
    if revents & libc::POLLOUT != 0 {
        f |= CLAP_POSIX_FD_WRITE;
    }
    if revents & (libc::POLLERR | libc::POLLHUP) != 0 {
        f |= CLAP_POSIX_FD_ERROR;
    }
    f
}

unsafe fn call(cb: &Callback, fd: i32, revents: i16) {
    match cb {
        Callback::ClapTimer(p, id) => {
            use clap_sys::ext::timer_support::*;
            let p = *p;
            let Some(ge) = (*p).get_extension else { return };
            let ext = ge(p, CLAP_EXT_TIMER_SUPPORT.as_ptr()) as *const clap_plugin_timer_support;
            if let Some(f) = ext.as_ref().and_then(|e| e.on_timer) {
                f(p, *id);
            }
        }
        Callback::ClapFd(p) => {
            use clap_sys::ext::posix_fd_support::*;
            let p = *p;
            let Some(ge) = (*p).get_extension else { return };
            let ext =
                ge(p, CLAP_EXT_POSIX_FD_SUPPORT.as_ptr()) as *const clap_plugin_posix_fd_support;
            if let Some(f) = ext.as_ref().and_then(|e| e.on_fd) {
                f(p, fd, clap_fd_flags(revents));
            }
        }
        Callback::Vst3Timer(t) => t.onTimer(),
        Callback::Vst3Fd(h) => h.onFDIsSet(fd),
    }
}

/// Run the handlers of ready descriptors (fd, revents) and due timers.
/// Handlers may register and unregister during the call.
pub fn dispatch(ready: &[(i32, i16)]) {
    let fd_calls: Vec<(Callback, i32, i16)> = RL.with(|rl| {
        let rl = rl.borrow();
        let mut v = Vec::new();
        for &(fd, rev) in ready {
            if rev == 0 {
                continue;
            }
            for f in rl.fds.iter().filter(|f| f.fd == fd) {
                v.push((f.cb.clone(), fd, rev));
            }
        }
        v
    });
    for (cb, fd, rev) in &fd_calls {
        // Still registered? (an earlier handler may have removed it)
        let live = RL.with(|rl| {
            rl.borrow()
                .fds
                .iter()
                .any(|f| f.fd == *fd && f.cb.key() == cb.key())
        });
        if live {
            unsafe { call(cb, *fd, *rev) };
        }
    }
    let now = mono_ns();
    let due: Vec<(u32, Callback)> = RL.with(|rl| {
        let mut rl = rl.borrow_mut();
        let mut v = Vec::new();
        for t in rl.timers.iter_mut() {
            if t.next <= now {
                v.push((t.id, t.cb.clone()));
                // Skip missed periods rather than firing a burst.
                while t.next <= now {
                    t.next += t.period_ns;
                }
            }
        }
        v
    });
    for (id, cb) in &due {
        let live = RL.with(|rl| rl.borrow().timers.iter().any(|t| t.id == *id));
        if live {
            unsafe { call(cb, -1, 0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timers_and_fds_register_and_unregister() {
        let p = 0x1000 as *const clap_plugin;
        let a = add_timer(10, |id| Callback::ClapTimer(p, id));
        let b = add_timer(1000, |id| Callback::ClapTimer(p, id));
        assert_ne!(a, b);
        let t = next_timeout_ms().unwrap();
        assert!((0..=10).contains(&t));
        assert!(remove_timer_id(a));
        assert!(next_timeout_ms().unwrap() > 10);
        assert!(remove_timers_of(p as usize));
        assert!(next_timeout_ms().is_none());
        add_fd(5, libc::POLLIN, Callback::ClapFd(p));
        add_fd(5, libc::POLLIN, Callback::ClapFd(p));
        assert_eq!(poll_fds(), vec![(5, libc::POLLIN)]);
        assert!(modify_fd(5, p as usize, libc::POLLOUT));
        assert_eq!(poll_fds(), vec![(5, libc::POLLOUT)]);
        assert!(remove_fd(-1, p as usize));
        assert!(poll_fds().is_empty());
        clear();
    }
}

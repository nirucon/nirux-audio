//! The helper's serve loop (main thread) and its audio thread.
use super::{runloop, HostFlags, Plugin, Processor};
use crate::proto::{read_msg, write_msg, Msg};
use crate::shm::{futex_wait, futex_wake, thread_cpu_ns, Shm, ST_DRY, ST_PROCESSED};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Pausing the audio thread for main-thread work on the plugin (restart,
/// VST3 state): the main thread raises `hold` with a new generation and
/// waits until the audio thread has suspended the processor and echoed the
/// generation in `parked`. While held, blocks are answered with the dry
/// input.
pub struct Gate {
    hold: AtomicBool,
    gen: AtomicU32,
    parked: AtomicU32,
    quit: AtomicBool,
}

impl Gate {
    fn new() -> Arc<Gate> {
        Arc::new(Gate {
            hold: AtomicBool::new(false),
            gen: AtomicU32::new(0),
            parked: AtomicU32::new(0),
            quit: AtomicBool::new(false),
        })
    }

    /// Returns false when the audio thread did not park in time (it is
    /// stuck in the plugin); the caller then goes on regardless.
    fn hold(&self, shm: &Shm) -> bool {
        let g = self.gen.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        self.hold.store(true, Ordering::SeqCst);
        for _ in 0..400 {
            futex_wake(&shm.header().req.0);
            if self.parked.load(Ordering::SeqCst) == g {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    fn release(&self) {
        self.hold.store(false, Ordering::SeqCst);
    }
}

struct SendPtr<T: ?Sized>(Box<T>);
unsafe impl<T: ?Sized> Send for SendPtr<T> {}

/// A delay line for bypass (the dry signal delayed by the latency).
struct Delay {
    l: Vec<f32>,
    r: Vec<f32>,
    w: usize,
}

fn try_realtime() {
    let prio = std::env::var("NIRUHOST_RT_PRIO")
        .ok()
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(60);
    if prio <= 0 {
        return;
    }
    unsafe {
        let p = libc::sched_param {
            sched_priority: prio,
        };
        // Refused without rtprio rights: then it stays a normal thread.
        libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &p);
    }
}

fn audio_thread(
    shm: Arc<Shm>,
    gate: Arc<Gate>,
    proc_: SendPtr<dyn Processor>,
    rate: f64,
    mut last: u32,
) {
    super::set_audio_thread();
    try_realtime();
    let mut proc_ = proc_.0;
    let h = shm.header();
    let max = shm.max_block();
    let [in_l, in_r, out_l, out_r] = shm.buffers();
    let cap = (rate as usize).clamp(1024, 768_000) + max;
    let mut delay = Delay {
        l: vec![0.0; cap],
        r: vec![0.0; cap],
        w: 0,
    };
    let mut running = false;
    loop {
        if gate.quit.load(Ordering::SeqCst) {
            break;
        }
        if gate.hold.load(Ordering::SeqCst) {
            if running {
                proc_.suspend();
                running = false;
            }
            gate.parked
                .store(gate.gen.load(Ordering::SeqCst), Ordering::SeqCst);
        }
        let r = h.req.0.load(Ordering::Acquire);
        if r == last {
            futex_wait(&h.req.0, r, Duration::from_millis(100));
            continue;
        }
        last = r;
        let t0 = thread_cpu_ns();
        let n = (h.frames.load(Ordering::Relaxed) as usize).min(max);
        let held = gate.hold.load(Ordering::SeqCst);
        unsafe {
            if held {
                std::ptr::copy_nonoverlapping(in_l, out_l, n);
                std::ptr::copy_nonoverlapping(in_r, out_r, n);
                h.status.store(ST_DRY, Ordering::Relaxed);
            } else {
                if !running {
                    proc_.resume();
                    running = true;
                }
                // Keep the dry signal for bypass before the plugin may
                // write over its input.
                for i in 0..n {
                    delay.l[(delay.w + i) % cap] = *in_l.add(i);
                    delay.r[(delay.w + i) % cap] = *in_r.add(i);
                }
                proc_.process(in_l, in_r, out_l, out_r, n);
                if h.bypass.load(Ordering::Relaxed) != 0 {
                    let lat = (h.latency.load(Ordering::Relaxed) as usize).min(cap - max);
                    for i in 0..n {
                        let at = (delay.w + i + cap - lat) % cap;
                        *out_l.add(i) = delay.l[at];
                        *out_r.add(i) = delay.r[at];
                    }
                }
                delay.w = (delay.w + n) % cap;
                h.status.store(ST_PROCESSED, Ordering::Relaxed);
            }
        }
        h.helper_cpu_ns
            .store(thread_cpu_ns().saturating_sub(t0), Ordering::Relaxed);
        h.reply.0.store(r, Ordering::Release);
        futex_wake(&h.reply.0);
    }
    if running {
        proc_.suspend();
    }
}

fn publish_latency(shm: &Shm, p: &mut dyn Plugin) {
    let h = shm.header();
    h.latency.store(p.latency(), Ordering::Relaxed);
    h.tail.store(p.tail(), Ordering::Relaxed);
}

/// The helper: `ctl_fd` is its end of the control socket pair, `shm_fd`
/// the audio block. Returns the exit code.
pub fn serve(ctl_fd: i32, shm_fd: i32) -> i32 {
    super::set_main_thread();
    // Plugins may start programs: do not hand them our descriptors.
    for fd in [ctl_fd, shm_fd] {
        unsafe {
            let fl = libc::fcntl(fd, libc::F_GETFD);
            if fl < 0 {
                eprintln!("{}: descriptor {fd} is not open", crate::HELPER_NAME);
                return 2;
            }
            libc::fcntl(fd, libc::F_SETFD, fl | libc::FD_CLOEXEC);
        }
    }
    let mut ctl = unsafe { UnixStream::from_raw_fd(ctl_fd) };
    let shm = match Shm::open(unsafe { OwnedFd::from_raw_fd(shm_fd) }) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            let _ = write_msg(&mut ctl, &Msg::Error(e));
            return 1;
        }
    };
    let (format, path, id, rate, max_block) = match read_msg(&mut ctl) {
        Ok(Msg::Load {
            format,
            path,
            id,
            rate,
            max_block,
        }) => (format, path, id, rate, max_block),
        Ok(_) => {
            let _ = write_msg(&mut ctl, &Msg::Error("expected load".into()));
            return 1;
        }
        Err(_) => return 1,
    };
    if max_block as usize > shm.max_block() {
        let _ = write_msg(
            &mut ctl,
            &Msg::Error("the block is larger than the audio block".into()),
        );
        return 1;
    }
    let flags = HostFlags::new();
    let mut plugin = match super::load(format, &path, &id, rate, max_block, flags.clone()) {
        Ok(p) => p,
        Err(e) => {
            let _ = write_msg(&mut ctl, &Msg::Error(e));
            return 1;
        }
    };
    publish_latency(&shm, plugin.as_mut());
    let gate = Gate::new();
    let Some(proc_) = plugin.take_processor() else {
        let _ = write_msg(&mut ctl, &Msg::Error("no processor".into()));
        return 1;
    };
    let audio = {
        // Read before the app hears "loaded": its first request may come
        // before this thread runs.
        let first = shm.header().req.0.load(Ordering::Acquire);
        let (s, g, p) = (shm.clone(), gate.clone(), SendPtr(proc_));
        std::thread::Builder::new()
            .name("plugin audio".into())
            .spawn(move || audio_thread(s, g, p, rate, first))
    };
    let Ok(audio) = audio else {
        let _ = write_msg(&mut ctl, &Msg::Error("no audio thread".into()));
        return 1;
    };
    let has_gui = plugin.has_gui();
    let loaded = Msg::Loaded {
        name: plugin.name(),
        latency: shm.header().latency.load(Ordering::Relaxed),
        tail: shm.header().tail.load(Ordering::Relaxed),
        has_gui,
    };
    if write_msg(&mut ctl, &loaded).is_err() {
        gate.quit.store(true, Ordering::SeqCst);
        futex_wake(&shm.header().req.0);
        let _ = audio.join();
        return 1;
    }
    main_loop(&mut ctl, &shm, &gate, &flags, plugin.as_mut());
    // Orderly end: stop the audio thread, then the plugin.
    plugin.hide_editor();
    gate.quit.store(true, Ordering::SeqCst);
    futex_wake(&shm.header().req.0);
    let _ = audio.join();
    drop(plugin);
    runloop::clear();
    0
}

fn main_loop(
    ctl: &mut UnixStream,
    shm: &Shm,
    gate: &Gate,
    flags: &HostFlags,
    plugin: &mut dyn Plugin,
) {
    use std::os::fd::AsRawFd;
    let ctl_fd = ctl.as_raw_fd();
    loop {
        let mut fds = vec![
            libc::pollfd {
                fd: ctl_fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: flags.wake_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        if let Some(fd) = plugin.editor_fd() {
            fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
        }
        let extra = fds.len();
        for (fd, ev) in runloop::poll_fds() {
            fds.push(libc::pollfd {
                fd,
                events: ev,
                revents: 0,
            });
        }
        // Editors draw from timers; without an editor, wake now and then.
        let mut timeout = if plugin.editor_open() { 30 } else { 250 };
        if let Some(t) = runloop::next_timeout_ms() {
            timeout = timeout.min(t.max(0));
        }
        let r = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if r < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            break;
        }
        if fds[1].revents != 0 {
            flags.drain();
        }
        if fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            let msg = match read_msg(ctl) {
                Ok(m) => m,
                Err(_) => break, // the app is gone
            };
            let quit = matches!(msg, Msg::Shutdown);
            let reply = handle(msg, shm, gate, plugin);
            if write_msg(ctl, &reply).is_err() || quit {
                break;
            }
        }
        let ready: Vec<(i32, i16)> = fds[extra..].iter().map(|p| (p.fd, p.revents)).collect();
        runloop::dispatch(&ready);
        if plugin.idle() {
            // A stuck audio thread does not block the restart forever.
            let _ = gate.hold(shm);
            plugin.restart();
            publish_latency(shm, plugin);
            gate.release();
        }
        shm.header()
            .editor_open
            .store(plugin.editor_open() as u32, Ordering::Relaxed);
    }
}

fn handle(msg: Msg, shm: &Shm, gate: &Gate, plugin: &mut dyn Plugin) -> Msg {
    let res: Result<Msg, String> = match msg {
        Msg::GetState => plugin.get_state().map(Msg::State),
        Msg::SetState(b) => {
            let hold = plugin.needs_hold_for_state();
            if hold {
                let _ = gate.hold(shm);
            }
            let r = plugin.set_state(&b);
            if hold {
                gate.release();
            }
            // A state can change the latency.
            publish_latency(shm, plugin);
            r.map(|_| Msg::Done)
        }
        Msg::ShowEditor => {
            let r = plugin.show_editor().map(|_| Msg::Done);
            shm.header()
                .editor_open
                .store(plugin.editor_open() as u32, Ordering::Relaxed);
            r
        }
        Msg::HideEditor => {
            plugin.hide_editor();
            shm.header().editor_open.store(0, Ordering::Relaxed);
            Ok(Msg::Done)
        }
        Msg::Bypass(on) => {
            shm.header().bypass.store(on as u32, Ordering::Relaxed);
            Ok(Msg::Done)
        }
        Msg::Offline(on) => {
            // A plugin that cannot be told renders as before: not an error.
            let _ = gate.hold(shm);
            plugin.set_offline(on);
            gate.release();
            // VST3 sets up again: the latency may change.
            publish_latency(shm, plugin);
            Ok(Msg::Done)
        }
        Msg::Ping | Msg::Shutdown => Ok(Msg::Done),
        other => Err(format!("unexpected request {other:?}")),
    };
    res.unwrap_or_else(Msg::Error)
}

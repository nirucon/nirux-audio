//! The app's side of a hosted plugin: [`Remote`] (control, any non-realtime
//! thread) and [`AudioPort`] (the realtime half).
use crate::proto::{read_msg, write_msg, Msg};
use crate::shm::{futex_wake, mono_ns, wait_for, Shm};
use crate::PluginDesc;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What a realtime [`AudioPort::process`] call did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processed {
    /// The buffers hold the plugin's output.
    Ok,
    /// The helper missed the deadline: the buffers are untouched (play
    /// them dry). The helper keeps going and normally catches up.
    Late,
    /// The helper process is gone: the buffers are untouched, and every
    /// later call returns `Dead` until the app spawns a new [`Remote`].
    Dead,
}

struct PortShared {
    shm: Shm,
    dead: AtomicBool,
    /// A duplicate of the control socket: hung up when the helper exits.
    life: OwnedFd,
}

impl PortShared {
    /// Is the helper gone? A zero-timeout poll (no allocation).
    fn check_dead(&self) -> bool {
        if self.dead.load(Ordering::Acquire) {
            return true;
        }
        let mut p = libc::pollfd {
            fd: self.life.as_raw_fd(),
            events: 0,
            revents: 0,
        };
        let r = unsafe { libc::poll(&mut p, 1, 0) };
        if r > 0 && p.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
            self.dead.store(true, Ordering::Release);
            return true;
        }
        false
    }
}

/// The realtime half of a [`Remote`]: the only thing an audio thread needs.
/// `Send`; it never allocates, locks or does I/O in [`AudioPort::process`]
/// (futex wake and wait, `clock_gettime`, and a zero-timeout `poll` only
/// after a missed deadline). Drop it on a non-realtime thread (dropping the
/// last handle unmaps the shared block).
pub struct AudioPort {
    sh: Arc<PortShared>,
    seq: u32,
    pending: bool,
    rate: f64,
    deadline_fraction: f64,
    offline_timeout: Duration,
    late: u64,
}

impl AudioPort {
    /// The plugin's latency in frames (kept current by the helper).
    pub fn latency(&self) -> u32 {
        self.sh.shm.header().latency.load(Ordering::Relaxed)
    }

    /// The plugin's tail in frames (as reported at load or restart).
    pub fn tail(&self) -> u32 {
        self.sh.shm.header().tail.load(Ordering::Relaxed)
    }

    pub fn max_block(&self) -> usize {
        self.sh.shm.max_block()
    }

    /// How many blocks came back [`Processed::Late`] so far.
    pub fn late_blocks(&self) -> u64 {
        self.late
    }

    /// The realtime deadline as a fraction of a block's duration (default
    /// 0.5: a 256-frame block at 48 kHz may take the helper 2.67 ms).
    pub fn set_deadline_fraction(&mut self, f: f64) {
        self.deadline_fraction = f.clamp(0.01, 4.0);
    }

    /// The offline limit per block (default 10 s).
    pub fn set_offline_timeout(&mut self, d: Duration) {
        self.offline_timeout = d;
    }

    /// Bypass: the helper outputs the input delayed by the latency (the
    /// plugin keeps running). Realtime safe (one atomic store).
    pub fn set_bypass(&self, on: bool) {
        self.sh
            .shm
            .header()
            .bypass
            .store(on as u32, Ordering::Relaxed);
    }

    /// The helper's thread CPU time for the last block (ns).
    pub fn helper_cpu_ns(&self) -> u64 {
        self.sh.shm.header().helper_cpu_ns.load(Ordering::Relaxed)
    }

    pub fn is_dead(&self) -> bool {
        self.sh.dead.load(Ordering::Acquire)
    }

    fn late_or_dead(&mut self) -> Processed {
        if self.sh.check_dead() {
            Processed::Dead
        } else {
            self.late += 1;
            Processed::Late
        }
    }

    /// One block of at most `max_block` frames.
    fn block(&mut self, l: &mut [f32], r: &mut [f32], deadline: u64) -> Processed {
        let h = self.sh.shm.header();
        if self.pending {
            // The helper is still on an earlier block: let it finish first.
            if !wait_for(&h.reply.0, self.seq, deadline) {
                return self.late_or_dead();
            }
            self.pending = false;
        }
        let n = l.len();
        let [in_l, in_r, out_l, out_r] = self.sh.shm.buffers();
        unsafe {
            std::ptr::copy_nonoverlapping(l.as_ptr(), in_l, n);
            std::ptr::copy_nonoverlapping(r.as_ptr(), in_r, n);
        }
        h.frames.store(n as u32, Ordering::Relaxed);
        self.seq = self.seq.wrapping_add(1);
        h.req.0.store(self.seq, Ordering::Release);
        futex_wake(&h.req.0);
        if !wait_for(&h.reply.0, self.seq, deadline) {
            self.pending = true;
            return self.late_or_dead();
        }
        unsafe {
            std::ptr::copy_nonoverlapping(out_l, l.as_mut_ptr(), n);
            std::ptr::copy_nonoverlapping(out_r, r.as_mut_ptr(), n);
        }
        Processed::Ok
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32], budget: Duration) -> Processed {
        if self.sh.dead.load(Ordering::Acquire) {
            return Processed::Dead;
        }
        let n = l.len().min(r.len());
        let max = self.max_block();
        let deadline = mono_ns() + budget.as_nanos() as u64;
        let mut at = 0;
        while at < n {
            let k = (n - at).min(max);
            match self.block(&mut l[at..at + k], &mut r[at..at + k], deadline) {
                Processed::Ok => at += k,
                other => return other,
            }
        }
        Processed::Ok
    }

    /// Process a stereo block in place, realtime safe. Blocks longer than
    /// `max_block` are processed in chunks within the same deadline.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) -> Processed {
        let n = l.len().min(r.len());
        let secs = n as f64 / self.rate * self.deadline_fraction;
        self.run(l, r, Duration::from_secs_f64(secs.max(0.0)))
    }

    /// Process with the offline limit (seconds per block): for renders.
    pub fn process_offline(&mut self, l: &mut [f32], r: &mut [f32]) -> Result<(), String> {
        let n = l.len().min(r.len());
        let max = self.max_block().max(1);
        let budget = self.offline_timeout * (n.div_ceil(max).max(1) as u32);
        match self.run(l, r, budget) {
            Processed::Ok => Ok(()),
            Processed::Late => {
                let h = self.sh.shm.header();
                Err(format!(
                    "the plugin took longer than {} s for a block (request {}, reply {})",
                    self.offline_timeout.as_secs_f64(),
                    h.req.0.load(Ordering::Relaxed),
                    h.reply.0.load(Ordering::Relaxed)
                ))
            }
            Processed::Dead => Err("the plugin's host process died".into()),
        }
    }
}

/// One hosted plugin instance in its own helper process. `Send`.
///
/// Control calls ([`Remote::state`], [`Remote::show_editor`], ...) block for
/// a reply with a timeout; a helper that misses it is killed and the
/// `Remote` is dead from then on. The audio calls go through the
/// [`AudioPort`] inside (or taken out with [`Remote::take_port`]).
pub struct Remote {
    desc: PluginDesc,
    child: Child,
    ctl: UnixStream,
    sh: Arc<PortShared>,
    port: Option<AudioPort>,
    name: String,
    has_gui: bool,
    rate: f64,
    timeout: Duration,
    /// Told to render offline (`set_offline`).
    offline: bool,
}

/// How long the helper may take to load a plugin.
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);

impl Remote {
    /// Start a helper, load the plugin at `rate` for blocks up to
    /// `max_block` frames, activate it and start processing.
    pub fn spawn(desc: &PluginDesc, rate: f64, max_block: usize) -> Result<Remote, String> {
        if !(rate > 0.0 && rate < 1e7) {
            return Err(format!("bad sample rate {rate}"));
        }
        let shm = Shm::create(max_block)?;
        let (mine, theirs) = UnixStream::pair().map_err(|e| format!("socketpair: {e}"))?;
        let cfd = theirs.as_raw_fd();
        let mfd = shm.fd().as_raw_fd();
        let helper = crate::helper_path();
        let mut cmd = Command::new(&helper);
        cmd.arg("--serve")
            .arg(cfd.to_string())
            .arg(mfd.to_string())
            .stdin(Stdio::null());
        // Plugins print; keep it on stderr (the app's log), not lost.
        if let Ok(e) = std::io::stderr().as_fd().try_clone_to_owned() {
            cmd.stdout(Stdio::from(e));
        }
        unsafe {
            // In the child only: let the two descriptors survive exec.
            cmd.pre_exec(move || {
                for fd in [cfd, mfd] {
                    let fl = libc::fcntl(fd, libc::F_GETFD);
                    if fl < 0 || libc::fcntl(fd, libc::F_SETFD, fl & !libc::FD_CLOEXEC) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        let child = cmd
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", helper.display()))?;
        drop(theirs);
        let life = mine
            .as_fd()
            .try_clone_to_owned()
            .map_err(|e| format!("dup: {e}"))?;
        let sh = Arc::new(PortShared {
            shm,
            dead: AtomicBool::new(false),
            life,
        });
        let port = AudioPort {
            sh: sh.clone(),
            seq: 0,
            pending: false,
            rate,
            deadline_fraction: 0.5,
            offline_timeout: Duration::from_secs(10),
            late: 0,
        };
        let mut me = Remote {
            desc: desc.clone(),
            child,
            ctl: mine,
            sh,
            port: Some(port),
            name: desc.name.clone(),
            has_gui: false,
            rate,
            timeout: Duration::from_secs(10),
            offline: false,
        };
        let load = Msg::Load {
            format: desc.format,
            path: desc.path.to_string_lossy().into_owned(),
            id: desc.id.clone(),
            rate,
            max_block: max_block as u32,
        };
        match me.call(&load, LOAD_TIMEOUT)? {
            Msg::Loaded { name, has_gui, .. } => {
                if !name.is_empty() {
                    me.name = name;
                }
                me.has_gui = has_gui;
                Ok(me)
            }
            other => {
                me.kill();
                Err(format!("unexpected answer to load: {other:?}"))
            }
        }
    }

    fn mark_dead(&mut self) {
        self.sh.dead.store(true, Ordering::Release);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn call(&mut self, m: &Msg, timeout: Duration) -> Result<Msg, String> {
        if self.sh.dead.load(Ordering::Acquire) {
            return Err(format!("{}: the plugin's host process is gone", self.name));
        }
        let _ = self.ctl.set_read_timeout(Some(timeout));
        let _ = self.ctl.set_write_timeout(Some(timeout));
        let res = write_msg(&mut self.ctl, m).and_then(|_| read_msg(&mut self.ctl));
        match res {
            Ok(Msg::Error(e)) => Err(format!("{}: {e}", self.name)),
            Ok(m) => Ok(m),
            Err(e) => {
                let why = if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) {
                    format!("did not answer within {} s", timeout.as_secs_f64())
                } else {
                    "stopped".to_string()
                };
                self.mark_dead();
                Err(format!("{}: the plugin's host process {why}", self.name))
            }
        }
    }

    pub fn desc(&self) -> &PluginDesc {
        &self.desc
    }

    /// The plugin's own name (from the plugin, else the scan's).
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn has_gui(&self) -> bool {
        self.has_gui
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The timeout for control calls (default 10 s).
    pub fn set_control_timeout(&mut self, d: Duration) {
        self.timeout = d;
    }

    /// The plugin's latency in frames. Never blocks.
    pub fn latency(&self) -> u32 {
        self.sh.shm.header().latency.load(Ordering::Relaxed)
    }

    /// The plugin's tail in frames. Never blocks.
    pub fn tail(&self) -> u32 {
        self.sh.shm.header().tail.load(Ordering::Relaxed)
    }

    /// The plugin's state (opaque bytes; store with
    /// [`crate::state_to_text`]).
    pub fn state(&mut self) -> Result<Vec<u8>, String> {
        match self.call(&Msg::GetState, self.timeout)? {
            Msg::State(b) => Ok(b),
            other => Err(format!("unexpected answer: {other:?}")),
        }
    }

    pub fn set_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        match self.call(&Msg::SetState(bytes.to_vec()), self.timeout)? {
            Msg::Done => Ok(()),
            other => Err(format!("unexpected answer: {other:?}")),
        }
    }

    /// Render offline or in real time (1.9.0): CLAP `render`, VST3
    /// `kOffline`. Offline, plugins that build what they play on a thread
    /// of their own (impulse responses, samples, models) wait for it, so
    /// a render is the same every time. The audio pauses while the helper
    /// changes it (not on the audio thread).
    pub fn set_offline(&mut self, on: bool) -> Result<(), String> {
        match self.call(&Msg::Offline(on), self.timeout)? {
            Msg::Done => {
                self.offline = on;
                Ok(())
            }
            other => Err(format!("unexpected answer: {other:?}")),
        }
    }

    /// Whether the plugin was last told to render offline.
    pub fn offline(&self) -> bool {
        self.offline
    }

    /// Open the plugin's editor in its own window (or raise it).
    pub fn show_editor(&mut self) -> Result<(), String> {
        match self.call(&Msg::ShowEditor, self.timeout)? {
            Msg::Done => Ok(()),
            other => Err(format!("unexpected answer: {other:?}")),
        }
    }

    pub fn hide_editor(&mut self) {
        let t = self.timeout;
        let _ = self.call(&Msg::HideEditor, t);
    }

    /// Is the editor window open? (Closing it with the window manager's
    /// close button counts.) Never blocks.
    pub fn editor_open(&self) -> bool {
        self.sh.shm.header().editor_open.load(Ordering::Relaxed) != 0
    }

    /// Delay-compensated bypass. Never blocks.
    pub fn set_bypass(&self, on: bool) {
        self.sh
            .shm
            .header()
            .bypass
            .store(on as u32, Ordering::Relaxed);
    }

    /// A round trip on the control channel.
    pub fn ping(&mut self) -> Result<(), String> {
        let t = self.timeout;
        self.call(&Msg::Ping, t).map(|_| ())
    }

    /// Is the helper alive? Never blocks.
    pub fn alive(&self) -> bool {
        !self.sh.check_dead()
    }

    /// Take the realtime half out (to move it to the audio thread).
    pub fn take_port(&mut self) -> Option<AudioPort> {
        self.port.take()
    }

    /// Give the realtime half back (it must be this Remote's own).
    pub fn put_port(&mut self, port: AudioPort) {
        if Arc::ptr_eq(&port.sh, &self.sh) {
            self.port = Some(port);
        }
    }

    pub fn port_mut(&mut self) -> Option<&mut AudioPort> {
        self.port.as_mut()
    }

    /// Realtime process through the port held inside. `Late` (untouched
    /// buffers) while the port is taken out.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) -> Processed {
        if self.sh.dead.load(Ordering::Acquire) {
            return Processed::Dead;
        }
        match self.port.as_mut() {
            Some(p) => p.process(l, r),
            None => Processed::Late,
        }
    }

    /// Process with the offline time limit (for renders).
    pub fn process_offline(&mut self, l: &mut [f32], r: &mut [f32]) -> Result<(), String> {
        let name = self.name.clone();
        match self.port.as_mut() {
            Some(p) => p.process_offline(l, r).map_err(|e| format!("{name}: {e}")),
            None => Err(format!("{name}: the audio port is in use elsewhere")),
        }
    }

    /// Push `latency()` frames of silence and return what comes out: the
    /// end of the signal that the latency held back. A render calls this
    /// after its last block and drops the first `latency()` frames.
    pub fn flush_latency(&mut self) -> Result<(Vec<f32>, Vec<f32>), String> {
        let n = self.latency() as usize;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        self.process_offline(&mut l, &mut r)?;
        Ok((l, r))
    }

    /// Stop the helper at once (a hung plugin). The Remote is dead after.
    pub fn kill(&mut self) {
        self.mark_dead();
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        if !self.sh.dead.load(Ordering::Acquire) {
            let _ = self.ctl.set_write_timeout(Some(Duration::from_millis(500)));
            let _ = write_msg(&mut self.ctl, &Msg::Shutdown);
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(2) {
                if let Ok(Some(_)) = self.child.try_wait() {
                    self.sh.dead.store(true, Ordering::Release);
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        self.mark_dead();
    }
}

/// Render a whole signal offline through a chain, compensating the chain's
/// latency: the output has the input's length and lines up with it. Each
/// stage gets `latency` extra frames of silence at the end so nothing is
/// cut off, and the first `latency` frames (the delay) are dropped. The
/// plugins are told they render offline (1.9.0) for the render and set
/// back to real time after, so the same input renders the same output.
pub fn render_offline(
    chain: &mut [Remote],
    l: &[f32],
    r: &[f32],
    block: usize,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    let was: Vec<bool> = chain.iter().map(|s| s.offline()).collect();
    let mut res = Ok(());
    for stage in chain.iter_mut() {
        res = res.and(stage.set_offline(true));
    }
    let out = res.and_then(|_| render_chain(chain, l, r, block));
    for (stage, w) in chain.iter_mut().zip(was) {
        if !w && stage.alive() {
            let _ = stage.set_offline(false);
        }
    }
    out
}

fn render_chain(
    chain: &mut [Remote],
    l: &[f32],
    r: &[f32],
    block: usize,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    let n = l.len().min(r.len());
    let mut a = l[..n].to_vec();
    let mut b = r[..n].to_vec();
    let block = block.max(1);
    for stage in chain.iter_mut() {
        let lat = stage.latency() as usize;
        a.resize(n + lat, 0.0);
        b.resize(n + lat, 0.0);
        let mut at = 0;
        while at < a.len() {
            let k = (a.len() - at).min(block);
            stage.process_offline(&mut a[at..at + k], &mut b[at..at + k])?;
            at += k;
        }
        a.drain(..lat);
        b.drain(..lat);
    }
    Ok((a, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>() {}

    #[test]
    fn handles_are_send() {
        assert_send::<Remote>();
        assert_send::<AudioPort>();
    }
}

//! 1.9.0 hw in the engine: which hardware inserts the device can play,
//! their sends connected to it, PING results into the project, the
//! feedback safety said, and renders that go through the hardware in
//! real time (export, stems, album, RENDER, FREEZE, PRINT).
use super::*;
use crate::hwinsert::{self, DeviceIo, HwInsert, HwRun, Ping};
use crate::ipc::{HwCmd, HwInfo, HwState};
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

/// A render asked of the live engine by a worker thread.
pub(super) struct LiveJob {
    p: Project,
    only: Option<u32>,
    from: i64,
    frames: usize,
    tail: bool,
    what: String,
    reply: mpsc::Sender<LiveReply>,
}

enum LiveReply {
    Progress(f32),
    Done(Vec<f32>, Vec<f32>),
    Stopped,
}

/// A live job that runs.
struct Running {
    job: LiveJob,
    /// Frames dropped from the front (the mix delay).
    lat: usize,
    total: usize,
    progress: Arc<AtomicUsize>,
    last_at: usize,
    moved: Instant,
    told: Instant,
    cancelled: bool,
}

/// The engine's hardware insert state.
pub(super) struct HwSide {
    /// Device playback channels with a hardware send connected.
    ports: Vec<u32>,
    /// What each insert got last (by slot id).
    found: HashMap<u32, Result<(), String>>,
    /// The state text each insert's settings were last applied from.
    applied: HashMap<u32, String>,
    /// The muting said already (by slot).
    muted_said: HashMap<u32, hwinsert::Muted>,
    pinging: HashMap<u32, Instant>,
    sent: Option<HwState>,
    sent_at: Instant,
    tick_at: Instant,
    peaks: HashMap<u32, (f32, f32)>,
    live_tx: mpsc::Sender<LiveJob>,
    live_rx: mpsc::Receiver<LiveJob>,
    job: Option<Running>,
    queue: VecDeque<LiveJob>,
    /// PRINT: the track rendered, the insert bypassed after.
    pub(super) print: Option<(u32, u32)>,
    /// CAPTURE (`capture_engine`).
    pub(super) capture: Option<crate::capture::Run>,
    pub(super) capture_done: String,
}

impl Default for HwSide {
    fn default() -> Self {
        let (live_tx, live_rx) = mpsc::channel();
        HwSide {
            ports: Vec::new(),
            found: HashMap::new(),
            applied: HashMap::new(),
            muted_said: HashMap::new(),
            pinging: HashMap::new(),
            sent: None,
            sent_at: Instant::now(),
            tick_at: Instant::now(),
            peaks: HashMap::new(),
            live_tx,
            live_rx,
            job: None,
            queue: VecDeque::new(),
            print: None,
            capture: None,
            capture_done: String::new(),
        }
    }
}

/// The renderer a worker thread's renders go through while a hardware
/// insert plays (`export::set_live`).
pub(super) struct LiveRenderer {
    tx: mpsc::Sender<LiveJob>,
    /// The inserts that play (by slot id).
    on: Vec<u32>,
    what: String,
}

impl crate::export::LiveRender for LiveRenderer {
    fn wants(&self, p: &Project) -> bool {
        hwinsert::needs_hardware(p, &self.on)
    }

    fn render(
        &mut self,
        p: &Project,
        only: Option<u32>,
        from: i64,
        frames: usize,
        tail: bool,
        progress: &mut dyn FnMut(f32),
    ) -> Option<(Vec<f32>, Vec<f32>)> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(LiveJob {
                p: p.clone(),
                only,
                from,
                frames,
                tail,
                what: self.what.clone(),
                reply,
            })
            .ok()?;
        loop {
            match rx.recv() {
                Ok(LiveReply::Progress(f)) => progress(f),
                Ok(LiveReply::Done(l, r)) => return Some((l, r)),
                Ok(LiveReply::Stopped) | Err(_) => return None,
            }
        }
    }
}

/// The aux pairs' names for "OUT 5 is used by CUE 2".
fn aux_name(k: usize) -> &'static str {
    ["CUE 2", "CUE 3", "CUE 4", "SPEAKERS B", "SPEAKERS C"]
        .get(k)
        .copied()
        .unwrap_or("another output")
}

impl Engine {
    /// What the device offers hardware inserts now.
    pub(super) fn hw_device(&self) -> DeviceIo {
        let Some(o) = self.audio.out.as_ref() else {
            return DeviceIo::default();
        };
        let mut taken = Vec::new();
        if let Some(p) = self.audio.profile.as_ref() {
            if let Some((a, b)) = p.cue {
                taken.push((a, "the CUE outputs".to_string()));
                taken.push((b, "the CUE outputs".to_string()));
            }
            for (k, pair) in p.aux().iter().enumerate() {
                if let Some((a, b)) = pair {
                    taken.push((*a, aux_name(k).to_string()));
                    taken.push((*b, aux_name(k).to_string()));
                }
            }
        }
        DeviceIo {
            device: self
                .audio
                .device
                .as_ref()
                .map(|d| d.id.clone())
                .unwrap_or_else(|| o.device().to_string()),
            rate: o.rate(),
            buffer: o.buffer_frames(),
            outputs: o.outputs().len(),
            inputs: self.audio.input_count as usize,
            sends: o.has_aux(),
            taken,
            estimate: self.audio.round_trip().max(0) as u32,
        }
    }

    /// The device opened (or another one): its sends are new, every
    /// insert is looked at again before the first program.
    pub(super) fn hw_opened(&mut self) {
        self.hw.ports.clear();
        self.hw.found.clear();
        self.hw.applied.clear();
        self.hw_refresh();
    }

    /// Look at every insert on the device: on or off, latency, sends
    /// connected. Returns whether the host must sync.
    fn hw_refresh(&mut self) -> bool {
        let dev = self.hw_device();
        let mut env: HashMap<u32, HwRun> = HashMap::new();
        let mut found: HashMap<u32, Result<(), String>> = HashMap::new();
        let mut used: Vec<(u32, String)> = Vec::new();
        let mut states: HashMap<u32, String> = HashMap::new();
        for (tid, s) in hwinsert::inserts(&self.project) {
            states.insert(s.id, s.state.clone());
            let h = HwInsert::parse(&s.state);
            let mut res = hwinsert::check(&h, &dev);
            if res.is_ok() && !s.bypass {
                if let Some((_, by)) = used.iter().find(|(c, _)| h.outs().contains(c)) {
                    res = Err(format!("its output is used by the insert on {by}"));
                }
            }
            if res.is_ok() && !s.bypass {
                let name = if tid == 0 {
                    "MASTER".to_string()
                } else {
                    self.project
                        .track(tid)
                        .map(|t| t.name.to_uppercase())
                        .unwrap_or_default()
                };
                for o in h.outs() {
                    used.push((o, name.clone()));
                }
            }
            let on = res.is_ok() && !s.bypass;
            env.insert(
                s.id,
                HwRun {
                    enabled: on,
                    latency: if on {
                        hwinsert::latency_on(&h, &dev)
                    } else {
                        0
                    },
                },
            );
            found.insert(s.id, res);
        }
        // The sends the playing inserts need.
        let mut want: Vec<u32> = used.iter().map(|(c, _)| *c).collect();
        want.sort_unstable();
        want.dedup();
        if let Some(o) = self.audio.out.as_ref() {
            for ch in self.hw.ports.clone() {
                if !want.contains(&ch) {
                    o.set_hw(ch as usize, false);
                }
            }
            let mut now = Vec::new();
            for ch in &want {
                if self.hw.ports.contains(ch) || o.set_hw(*ch as usize, true) {
                    now.push(*ch);
                }
            }
            self.hw.ports = now;
        } else {
            self.hw.ports.clear();
        }
        let changed = env != self.host.hw_env || states != self.hw.applied;
        self.host.hw_env = env;
        self.hw.found = found;
        self.hw.applied = states;
        changed
    }

    /// Every tick: the inserts on the device, PINGs finished, the safety,
    /// the real-time renders.
    pub(super) fn hw_tick(&mut self) {
        while let Ok(j) = self.hw.live_rx.try_recv() {
            self.hw.queue.push_back(j);
        }
        self.live_tick();
        self.capture_tick();
        if self.hw.tick_at.elapsed() < Duration::from_millis(40) {
            return;
        }
        self.hw.tick_at = Instant::now();
        let has = !hwinsert::inserts(&self.project).is_empty();
        if !has && self.hw.ports.is_empty() && self.host.hw_env.is_empty() {
            if self.hw.sent.as_ref().is_some_and(|s| !s.inserts.is_empty()) || self.hw.job.is_some()
            {
                self.send_hw(true);
            }
            return;
        }
        if self.hw_refresh() {
            self.need_sync = true;
        }
        // PINGs and the safety.
        let ctls: Vec<(u32, Arc<hwinsert::HwCtl>)> = self
            .host
            .slots
            .iter()
            .filter_map(|(id, s)| s.hw.clone().map(|c| (*id, c)))
            .collect();
        for (id, ctl) in ctls {
            // A cancelled CAPTURE's buffer.
            if self.hw.capture.as_ref().map(|r| r.slot) != Some(id) {
                drop(ctl.take_capture());
            }
            if let Some(res) = ctl.take_ping() {
                self.hw.pinging.remove(&id);
                self.ping_done(id, res);
            }
            match ctl.muted() {
                Some(m) => {
                    if self.hw.muted_said.get(&id) != Some(&m) {
                        self.hw.muted_said.insert(id, m);
                        let name = self.hw_name(id);
                        self.message(
                            &format!(
                                "{name}: muted, {}. Check the cables and levels, then REARM it",
                                m.why()
                            ),
                            true,
                        );
                    }
                }
                None => {
                    self.hw.muted_said.remove(&id);
                }
            }
            let (s, r) = ctl.take_peaks();
            let e = self.hw.peaks.entry(id).or_insert((0.0, 0.0));
            // A meter that falls back slowly (about 20 dB a second).
            e.0 = s.max(e.0 * 0.6);
            e.1 = r.max(e.1 * 0.6);
        }
        self.hw
            .pinging
            .retain(|_, t| t.elapsed() < Duration::from_secs(8));
        self.send_hw(false);
    }

    /// The name an insert goes by in messages: "HW 3/4 on GTR".
    fn hw_name(&self, slot: u32) -> String {
        let Some(s) = self.project.slot(slot) else {
            return "The hardware insert".into();
        };
        let h = HwInsert::parse(&s.state);
        let on = match self.project.slot_track(slot) {
            Some(t) => t.name.to_uppercase(),
            None => "MASTER".into(),
        };
        format!("{} on {on}", h.chip())
    }

    /// The state for the windows (sent when it changed, the meters at
    /// most every 100 ms).
    pub(super) fn send_hw(&mut self, force: bool) {
        let dev = self.hw_device();
        let mut inserts = Vec::new();
        for (tid, s) in hwinsert::inserts(&self.project) {
            let h = HwInsert::parse(&s.state);
            let run = self.host.hw_env.get(&s.id).copied().unwrap_or_default();
            let why = match self.hw.found.get(&s.id) {
                Some(Err(e)) if !s.bypass => e.clone(),
                _ => String::new(),
            };
            let ctl = self.host.slots.get(&s.id).and_then(|i| i.hw.clone());
            let (ps, pr) = self.hw.peaks.get(&s.id).copied().unwrap_or((0.0, 0.0));
            let to_db = |v: f32| (20.0 * v.max(1e-6).log10()).round().max(-120.0);
            let fresh = h.ping_fresh(&dev.device, dev.rate, dev.buffer);
            inserts.push(HwInfo {
                slot: s.id,
                track: tid,
                on: run.enabled,
                why,
                latency: run.latency,
                pinged: fresh,
                stale: h.ping.is_some() && !fresh,
                pinging: self.hw.pinging.contains_key(&s.id),
                muted: ctl
                    .and_then(|c| c.muted())
                    .map(|m| m.why().to_string())
                    .unwrap_or_default(),
                send_db: to_db(ps),
                ret_db: to_db(pr),
            });
        }
        let live = self.hw.job.as_ref().map(|r| {
            let at = r.progress.load(Ordering::Relaxed);
            (
                r.job.what.clone(),
                (at as f32 / r.total.max(1) as f32).min(1.0),
            )
        });
        let state = HwState {
            inserts,
            rate: dev.rate,
            live,
            capture: self.capture_line(),
            capture_done: self.hw.capture_done.clone(),
        };
        let quiet = self.hw.sent_at.elapsed() < Duration::from_millis(100);
        if !force && (self.hw.sent.as_ref() == Some(&state) || quiet) {
            return;
        }
        self.hw.sent = Some(state.clone());
        self.hw.sent_at = Instant::now();
        self.broadcast(&FromEngine::Hw { state });
    }

    /// `ToEngine::Hw`.
    pub(super) fn hw_cmd(&mut self, cmd: HwCmd) {
        match cmd {
            HwCmd::Get => {}
            HwCmd::Ping { slot } => self.ping(slot),
            HwCmd::Rearm { slot } => {
                if let Some(c) = self.host.slots.get(&slot).and_then(|i| i.hw.clone()) {
                    c.rearm.store(true, Ordering::Release);
                    let name = self.hw_name(slot);
                    self.message(&format!("{name}: on again"), false);
                }
            }
            HwCmd::Print { slot } => self.print(slot),
            HwCmd::Cancel => {
                self.live_cancel();
                self.capture_cancel();
            }
            HwCmd::Capture { slot, name } => self.capture_start(slot, &name),
        }
        self.send_hw(true);
    }

    fn ping(&mut self, slot: u32) {
        let name = self.hw_name(slot);
        if self.rec.is_some() {
            return self.message("PING waits until the recording stops", true);
        }
        if let Some(Err(e)) = self.hw.found.get(&slot) {
            return self.message(&format!("{name} is off: {e}"), true);
        }
        let rate = self.audio.rate();
        let Some(ctl) = self.host.slots.get(&slot).and_then(|i| i.hw.clone()) else {
            return self.message(&format!("{name} is not playing"), true);
        };
        if !ctl.ask_ping(rate) {
            return self.message(&format!("{name}: is it on (not bypassed)?"), true);
        }
        self.hw.pinging.insert(slot, Instant::now());
        self.message(&format!("PING {name}: clicks out and back ..."), false);
    }

    fn ping_done(&mut self, slot: u32, res: Result<u32, hwinsert::PingFail>) {
        let name = self.hw_name(slot);
        match res {
            Ok(frames) => {
                let Some(s) = self.project.slot(slot) else {
                    return;
                };
                let dev = self.hw_device();
                let mut h = HwInsert::parse(&s.state);
                h.ping = Some(Ping {
                    frames,
                    device: dev.device.clone(),
                    rate: dev.rate,
                    buffer: dev.buffer,
                });
                self.apply(
                    Op::SetSlotState {
                        id: slot,
                        state: h.to_state(),
                    },
                    None,
                );
                let ms = frames as f64 * 1000.0 / dev.rate.max(1) as f64;
                self.message(
                    &format!(
                        "PING {name}: {frames} frames ({ms:.2} ms), every click agreed; \
                         the delay compensation follows"
                    ),
                    false,
                );
            }
            Err(e) => self.message(&format!("PING {name}: {}", e.why()), true),
        }
    }

    // ------------------------------------------------------------ PRINT

    fn print(&mut self, slot: u32) {
        let name = self.hw_name(slot);
        let Some(t) = self.project.slot_track(slot).cloned() else {
            return self.message(
                "PRINT works on a track's insert (EXPORT the mix for the master)",
                true,
            );
        };
        if t.kind != TrackKind::Audio && t.kind != TrackKind::Instrument {
            return self.message("PRINT works on audio and instrument tracks", true);
        }
        if let Some(Err(e)) = self.hw.found.get(&slot) {
            return self.message(&format!("{name} is off: {e}"), true);
        }
        if self.project.slot(slot).is_some_and(|s| s.bypass) {
            return self.message(&format!("{name} is bypassed: nothing to print"), true);
        }
        self.hw.print = Some((t.id, slot));
        self.render_in_place(t.id, true, Vec::new());
    }

    /// PRINT's render is in: bypass the insert in the same undo step.
    pub(super) fn print_ops(&mut self, track: u32, ops: &mut Vec<Op>) -> bool {
        match self.hw.print.take() {
            Some((t, slot)) if t == track => {
                ops.push(Op::BypassSlot { id: slot, on: true });
                true
            }
            other => {
                self.hw.print = other;
                false
            }
        }
    }

    // ------------------------------------------------------------ real time

    /// The renderer a render thread uses, when a hardware insert plays:
    /// its renders then run in real time through the live engine.
    pub(super) fn live_renderer(&self, what: &str) -> Option<LiveRenderer> {
        let on: Vec<u32> = self
            .host
            .hw_env
            .iter()
            .filter(|(_, r)| r.enabled)
            .map(|(id, _)| *id)
            .collect();
        (!on.is_empty()).then(|| LiveRenderer {
            tx: self.hw.live_tx.clone(),
            on,
            what: what.to_string(),
        })
    }

    /// A real-time render runs (the transport and syncs wait).
    pub(super) fn live_busy(&self) -> bool {
        self.hw.job.is_some() || self.hw.capture.is_some()
    }

    fn live_tick(&mut self) {
        if self.hw.job.is_none() {
            let Some(job) = self.hw.queue.pop_front() else {
                return;
            };
            self.live_start(job);
            return;
        }
        let Some(r) = self.hw.job.as_mut() else {
            return;
        };
        if let Some(cap) = self.host.captured.take() {
            let r = self.hw.job.take().expect("a job");
            self.live_finish(r, *cap);
            return;
        }
        let at = r.progress.load(Ordering::Relaxed);
        if at != r.last_at {
            r.last_at = at;
            r.moved = Instant::now();
        }
        let mut tell = false;
        if r.told.elapsed() >= Duration::from_millis(100) {
            r.told = Instant::now();
            let _ = r.job.reply.send(LiveReply::Progress(
                (at as f32 / r.total.max(1) as f32).min(1.0),
            ));
            tell = true;
        }
        let (cancelled, moved) = (r.cancelled, r.moved.elapsed());
        if tell {
            self.send_hw(false);
        }
        // Cancelled and nothing came back (the device went away).
        if cancelled && moved > Duration::from_secs(5) {
            let r = self.hw.job.take().expect("a job");
            let _ = r.job.reply.send(LiveReply::Stopped);
            self.host.only = None;
            self.need_sync = true;
            return;
        }
        // The device stopped (or went away): give up.
        if moved > Duration::from_secs(5) && !cancelled {
            self.message(
                "Real-time render: the device stopped playing; it was cancelled",
                true,
            );
            self.live_cancel();
        }
    }

    fn live_start(&mut self, job: LiveJob) {
        if self.rec.is_some() {
            let _ = job.reply.send(LiveReply::Stopped);
            return self.message(
                "A real-time render waits for no recording: stop it first",
                true,
            );
        }
        if self.audio.out.is_none() {
            let _ = job.reply.send(LiveReply::Stopped);
            return self.message("A real-time render needs the audio device", true);
        }
        if job.p.sample_rate != self.audio.rate() {
            let _ = job.reply.send(LiveReply::Stopped);
            return self.message(
                &format!(
                    "A real-time render needs the project's rate ({} Hz) on the device (now {} Hz)",
                    job.p.sample_rate,
                    self.audio.rate()
                ),
                true,
            );
        }
        self.stop();
        self.host.only = job.only;
        self.host.sync(&job.p, &self.dir);
        let rate = self.audio.rate();
        let lat = self
            .host
            .mix_delay
            .max(crate::engine::dsp::limiter_look(rate as f32));
        let main = job.frames + lat;
        let tail_max = (crate::export::TAIL_MAX_SECS * rate as f64) as usize;
        let cap = crate::engine::rt::Capture::new(
            main,
            job.tail,
            tail_max,
            rate as f32,
            crate::export::TAIL_FLOOR,
        );
        let progress = cap.progress.clone();
        let total = main;
        self.host.send(Cmd::Capture(Some(cap)));
        self.host.send(Cmd::Locate(job.from));
        self.host.send(Cmd::Play);
        self.host.status.playing.store(true, Ordering::Relaxed);
        let secs = job.frames as f64 / rate.max(1) as f64;
        self.message(
            &format!(
                "{} in real time through the hardware ({:.0} s; Escape or CANCEL stops it)",
                job.what, secs
            ),
            false,
        );
        self.hw.job = Some(Running {
            job,
            lat,
            total,
            progress,
            last_at: 0,
            moved: Instant::now(),
            told: Instant::now(),
            cancelled: false,
        });
        self.send_hw(true);
    }

    fn live_finish(&mut self, r: Running, cap: crate::engine::rt::Capture) {
        self.host.send(Cmd::Stop);
        self.host.status.playing.store(false, Ordering::Relaxed);
        self.host.only = None;
        self.host.sync(&self.project, &self.dir);
        self.need_sync = false;
        if !cap.full || r.cancelled {
            let _ = r.job.reply.send(LiveReply::Stopped);
            self.send_hw(true);
            return;
        }
        let at = cap.at;
        let crate::engine::rt::Capture {
            mut l, r: mut rr, ..
        } = cap;
        l.truncate(at);
        rr.truncate(at);
        let lat = r.lat.min(l.len());
        l.drain(..lat);
        rr.drain(..lat);
        if r.job.tail {
            let f = crate::export::TAIL_FLOOR;
            let last = (0..l.len())
                .rev()
                .find(|&i| l[i].abs() >= f || rr[i].abs() >= f)
                .map(|i| i + 1)
                .unwrap_or(0);
            let keep = last.max(r.job.frames).min(l.len());
            l.truncate(keep);
            rr.truncate(keep);
        } else {
            l.truncate(r.job.frames);
            rr.truncate(r.job.frames);
        }
        let _ = r.job.reply.send(LiveReply::Done(l, rr));
        self.send_hw(true);
    }

    /// Stop the real-time render (and those waiting).
    pub(super) fn live_cancel(&mut self) {
        for j in self.hw.queue.drain(..) {
            let _ = j.reply.send(LiveReply::Stopped);
        }
        if let Some(r) = self.hw.job.as_mut() {
            r.cancelled = true;
            self.host.send(Cmd::Capture(None));
            self.host.send(Cmd::Stop);
            self.message("Real-time render cancelled", false);
        }
        if self.hw.capture.is_some() {
            self.capture_cancel();
        }
    }
}

// ---------------------------------------------------------------- CAPTURE

impl Engine {
    /// CAPTURE through insert `slot` as `name`.
    fn capture_start(&mut self, slot: u32, name: &str) {
        let label = self.hw_name(slot);
        if self.hw.capture.is_some() || self.hw.job.is_some() {
            return self.message("A capture or a real-time render runs already", true);
        }
        if self.rec.is_some() {
            return self.message("CAPTURE waits until the recording stops", true);
        }
        if let Some(Err(e)) = self.hw.found.get(&slot) {
            return self.message(&format!("{label} is off: {e}"), true);
        }
        let dev = self.hw_device();
        if dev.rate != crate::capture::RATE {
            return self.message(
                &format!(
                    "CAPTURE needs the device at 48 kHz (NAM trains at 48 kHz); it runs at {} Hz",
                    dev.rate
                ),
                true,
            );
        }
        let Some(s) = self.project.slot(slot) else {
            return;
        };
        let h = HwInsert::parse(&s.state);
        let Some(ping) = h
            .ping
            .as_ref()
            .filter(|_| h.ping_fresh(&dev.device, dev.rate, dev.buffer))
        else {
            return self.message(
                &format!("{label}: PING it first (on this device, rate and buffer)"),
                true,
            );
        };
        let Some(ctl) = self.host.slots.get(&slot).and_then(|i| i.hw.clone()) else {
            return self.message(&format!("{label} is not playing"), true);
        };
        let (sig, src) = crate::capture::signal();
        let (buf, head) = crate::capture::capture_buf(&sig, dev.rate);
        let total = buf.got.len();
        self.stop();
        if !ctl.ask(Box::new(buf), true) {
            return self.message(&format!("{label}: is it on (not bypassed)?"), true);
        }
        let name = if name.trim().is_empty() {
            h.chip()
        } else {
            name.trim().to_string()
        };
        self.hw.capture_done.clear();
        self.message(
            &format!(
                "CAPTURE {name}: {:.0} s of the {} signal through {label} ...",
                total as f64 / dev.rate as f64,
                if src == "nam-v3" { "NAM" } else { "NIRUDAW" }
            ),
            false,
        );
        self.hw.capture = Some(crate::capture::Run {
            slot,
            name,
            signal_src: src,
            sig_len: sig.len(),
            head,
            ping: ping.frames,
            total,
            started: Instant::now(),
        });
        // The signal itself is written with the pair (kept until then).
        CAPTURE_SIG.with(|c| *c.borrow_mut() = sig);
    }

    /// The CAPTURE line for the windows.
    fn capture_line(&self) -> Option<(String, f32)> {
        let run = self.hw.capture.as_ref()?;
        let ctl = self.host.slots.get(&run.slot).and_then(|i| i.hw.clone())?;
        let at = ctl.ping_pos.load(Ordering::Relaxed);
        Some((
            run.name.clone(),
            (at as f32 / run.total.max(1) as f32).min(1.0),
        ))
    }

    fn capture_tick(&mut self) {
        let Some(run) = self.hw.capture.as_ref() else {
            return;
        };
        let Some(ctl) = self.host.slots.get(&run.slot).and_then(|i| i.hw.clone()) else {
            self.hw.capture = None;
            return self.message("CAPTURE: the insert went away", true);
        };
        let Some(buf) = ctl.take_capture() else {
            if run.started.elapsed() > Duration::from_secs(3600) {
                self.capture_cancel();
            }
            self.send_hw(false);
            return;
        };
        let run = self.hw.capture.take().expect("a capture");
        let sig = CAPTURE_SIG.with(|c| std::mem::take(&mut *c.borrow_mut()));
        let done = (|| -> Result<String, String> {
            let (out, lag) = crate::capture::align(&buf, run.head, run.sig_len)?;
            if lag.abs_diff(run.ping) > 1 {
                return Err(format!(
                    "its clicks came back at {lag} frames, the PING said {}: PING again",
                    run.ping
                ));
            }
            let (pk, rms) = crate::capture::check_levels(&out)?;
            let s = self.project.slot(run.slot).ok_or("the insert went away")?;
            let h = HwInsert::parse(&s.state);
            let dev = self.hw_device();
            let in_pk = sig.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let meta = crate::capture::Meta {
                name: run.name.clone(),
                signal: run.signal_src.into(),
                rate: dev.rate,
                frames: sig.len(),
                ping_frames: run.ping,
                measured_frames: lag,
                aligned: true,
                input_peak_db: 20.0 * in_pk.max(1e-9).log10(),
                output_peak_db: pk,
                output_rms_db: rms,
                insert: h,
                device: dev.device.clone(),
                track: self
                    .project
                    .slot_track(run.slot)
                    .map(|t| t.name.clone())
                    .unwrap_or_else(|| "MASTER".into()),
                made: crate::project::now_secs(),
            };
            let dir = crate::capture::folder(&run.name);
            crate::capture::write(&dir, &sig, &out, &meta)?;
            Ok(format!(
                "CAPTURE {}: {} (peak {pk:.1} dBFS, lined up at {lag} frames). Train it with \
                 tools/nam-train.sh \"{}\"",
                run.name,
                dir.display(),
                dir.display()
            ))
        })();
        match done {
            Ok(line) => {
                self.hw.capture_done = line.clone();
                self.message(&line, false);
            }
            Err(e) => {
                self.hw.capture_done = format!("CAPTURE {}: {e}", run.name);
                self.message(&format!("CAPTURE {}: {e}", run.name), true);
            }
        }
        self.send_hw(true);
    }

    fn capture_cancel(&mut self) {
        if let Some(run) = self.hw.capture.take() {
            // The buffer comes back when it is done; `hw_tick` drops it.
            CAPTURE_SIG.with(|c| c.borrow_mut().clear());
            self.message(&format!("CAPTURE {} cancelled", run.name), false);
        }
    }
}

thread_local! {
    /// The signal of the CAPTURE that runs (the control thread's).
    static CAPTURE_SIG: std::cell::RefCell<Vec<f32>> = const { std::cell::RefCell::new(Vec::new()) };
}

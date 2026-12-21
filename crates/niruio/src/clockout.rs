//! MIDI clock out (NIRU SYNC): 24 ticks a quarter note on the sync
//! timeline, Start when the group starts at beat 0 and Stop when it stops,
//! sent through the ALSA sequencer to every hardware MIDI output (an AKAI
//! MPK mini 3 set to external clock locks its arpeggiator and Note Repeat
//! to it), and to anything else subscribed to the port "clock out".
//!
//! A thread of its own sends each tick when it is due (an absolute sleep
//! on CLOCK_MONOTONIC, never the audio thread), reading the timeline from
//! [`crate::sync::Shared`] every time, so a tempo change or a new leader
//! takes effect at the next tick. Ticks go out `lead` early: the output
//! latency plus one block, so notes a controller plays on a tick arrive in
//! time to be heard on that tick.
//!
//! Which app sends: [`ClockMode::Leader`] (the default) only while this
//! app leads the group, so one clock reaches the hardware however many
//! apps run; [`ClockMode::Always`] this app whether it leads or not (for
//! a device only this app drives; two apps on Always would send two
//! clocks); [`ClockMode::Off`] never.
use crate::midi::{
    SeqApi, SeqEvent, CAP_READ, CAP_SUBS_READ, CAP_SUBS_WRITE, CAP_WRITE, EV_CLOCK, EV_CONTINUE,
    EV_START, EV_STOP, TYPE_APPLICATION, TYPE_MIDI_GENERIC,
};
use crate::sync::{now_ns, Shared};
use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

/// Ticks per quarter note.
pub const PPQ: f64 = 24.0;

/// Who sends clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClockMode {
    Off,
    /// While this app leads the group (the default).
    #[default]
    Leader,
    /// Always, also when another app leads.
    Always,
}

impl ClockMode {
    pub fn parse(s: &str) -> Option<ClockMode> {
        match s.trim() {
            "off" => Some(ClockMode::Off),
            "leader" | "lead" => Some(ClockMode::Leader),
            "always" | "all" => Some(ClockMode::Always),
            _ => None,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            ClockMode::Off => "off",
            ClockMode::Leader => "leader",
            ClockMode::Always => "always",
        }
    }
    /// The next one (a button that steps through them).
    pub fn next(self) -> ClockMode {
        match self {
            ClockMode::Off => ClockMode::Leader,
            ClockMode::Leader => ClockMode::Always,
            ClockMode::Always => ClockMode::Off,
        }
    }
    fn from_u8(v: u8) -> ClockMode {
        match v {
            0 => ClockMode::Off,
            2 => ClockMode::Always,
            _ => ClockMode::Leader,
        }
    }
    fn to_u8(self) -> u8 {
        match self {
            ClockMode::Off => 0,
            ClockMode::Leader => 1,
            ClockMode::Always => 2,
        }
    }
}

/// Where the clock bytes go (the ALSA sequencer, or a test's list).
pub trait ClockSink: Send {
    /// One realtime byte: 0xF8 clock, 0xFA start, 0xFB continue, 0xFC stop.
    fn send(&mut self, byte: u8);
    /// Now and then (about every two seconds): follow hot-plugged outputs.
    fn housekeeping(&mut self) {}
}

/// A running clock out. Dropping it stops the thread (a running clock
/// sends Stop first).
pub struct ClockOut {
    mode: Arc<AtomicU8>,
    lead: Arc<AtomicI64>,
    stop: Arc<AtomicBool>,
    sending: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ClockOut {
    /// Clock through the ALSA sequencer as client `client_name`, port
    /// "clock out", connected to every hardware MIDI output when
    /// `hardware` (tests connect their own reader instead).
    pub fn open(
        client_name: &str,
        shared: Arc<Shared>,
        mode: ClockMode,
        hardware: bool,
    ) -> Result<ClockOut, String> {
        let sink = AlsaClock::open(client_name, hardware, None)?;
        Ok(ClockOut::start(Box::new(sink), shared, mode))
    }

    /// Like `open` with `hardware`, but only to the hardware outputs whose
    /// client or port name contains `only` (case does not matter), e.g.
    /// "MPC" for an AKAI MPC One; an empty `only` is every output.
    pub fn open_to(
        client_name: &str,
        shared: Arc<Shared>,
        mode: ClockMode,
        only: &str,
    ) -> Result<ClockOut, String> {
        let only = only.trim();
        let only = (!only.is_empty()).then(|| only.to_lowercase());
        let sink = AlsaClock::open(client_name, true, only)?;
        Ok(ClockOut::start(Box::new(sink), shared, mode))
    }

    /// Clock into any sink.
    pub fn start(mut sink: Box<dyn ClockSink>, shared: Arc<Shared>, mode: ClockMode) -> ClockOut {
        let m = Arc::new(AtomicU8::new(mode.to_u8()));
        let lead = Arc::new(AtomicI64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let sending = Arc::new(AtomicBool::new(false));
        let thread = {
            let (m, lead, stop, sending) = (m.clone(), lead.clone(), stop.clone(), sending.clone());
            std::thread::Builder::new()
                .name("niru-clock-out".into())
                .spawn(move || {
                    let mut c = Clocker::default();
                    let mut last_house = now_ns();
                    sink.housekeeping();
                    while !stop.load(Ordering::Acquire) {
                        let now = now_ns();
                        if now - last_house > 2_000_000_000 {
                            last_house = now;
                            sink.housekeeping();
                        }
                        let mode = ClockMode::from_u8(m.load(Ordering::Relaxed));
                        let on = shared.active()
                            && match mode {
                                ClockMode::Off => false,
                                ClockMode::Leader => shared.leader(),
                                ClockMode::Always => true,
                            };
                        sending.store(on, Ordering::Relaxed);
                        let wait = c.step(
                            on,
                            shared.timeline().as_ref(),
                            now,
                            lead.load(Ordering::Relaxed),
                            &mut |b| sink.send(b),
                        );
                        sleep_until(now + wait.clamp(0, 10_000_000));
                    }
                    c.step(false, None, now_ns(), 0, &mut |b| sink.send(b));
                })
                .ok()
        };
        ClockOut {
            mode: m,
            lead,
            stop,
            sending,
            thread,
        }
    }

    pub fn set_mode(&self, mode: ClockMode) {
        self.mode.store(mode.to_u8(), Ordering::Relaxed);
    }

    pub fn mode(&self) -> ClockMode {
        ClockMode::from_u8(self.mode.load(Ordering::Relaxed))
    }

    /// How early ticks go out (ns): the output latency plus a block.
    pub fn set_lead_ns(&self, ns: i64) {
        self.lead.store(ns.clamp(0, 200_000_000), Ordering::Relaxed);
    }

    /// This app sends clock now.
    pub fn sending(&self) -> bool {
        self.sending.load(Ordering::Relaxed)
    }
}

impl Drop for ClockOut {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn sleep_until(t: i64) {
    let ts = libc::timespec {
        tv_sec: (t / 1_000_000_000) as libc::time_t,
        tv_nsec: (t % 1_000_000_000) as libc::c_long,
    };
    // SAFETY: a valid timespec; an interrupted sleep just returns early.
    unsafe {
        libc::clock_nanosleep(
            libc::CLOCK_MONOTONIC,
            libc::TIMER_ABSTIME,
            &ts,
            std::ptr::null_mut(),
        )
    };
}

/// The tick logic (no thread, no I/O: the tests drive it).
#[derive(Clone, Debug, Default)]
pub(crate) struct Clocker {
    /// The next tick's number (tick k is beat k / 24).
    next: Option<i64>,
    /// The receiver was told the group plays.
    playing: bool,
    on: bool,
    pw: crate::sync::Piecewise,
}

impl Clocker {
    /// Send what is due at `now`; returns how long until the next tick
    /// (ns).
    pub(crate) fn step(
        &mut self,
        on: bool,
        tl: Option<&crate::sync::Timeline>,
        now: i64,
        lead: i64,
        send: &mut dyn FnMut(u8),
    ) -> i64 {
        let Some(tl) = tl.filter(|_| on) else {
            if self.on && self.playing {
                send(0xFC);
            }
            self.on = false;
            self.playing = false;
            self.next = None;
            return 20_000_000;
        };
        let heard_t = now + lead;
        self.pw.update(*tl, heard_t);
        let Some(seg) = self.pw.get(heard_t) else {
            return 20_000_000;
        };
        if !self.on {
            // Taking over a running group: no Start in the middle of it.
            self.on = true;
            self.playing = seg.playing && seg.beat_at(heard_t) >= 0.0;
            self.next = None;
        }
        let heard = seg.beat_at(heard_t);
        let k = match self.next {
            Some(k) if (k as f64 / PPQ - heard).abs() < 0.5 => k,
            _ => (heard * PPQ).ceil() as i64,
        };
        let due = seg.time_at(k as f64 / PPQ) - lead;
        if due > now {
            self.next = Some(k);
            // A change takes effect before the tick: look again then.
            let wait = match self.pw.switch_after(heard_t) {
                Some(s) if s - lead < due => (s - lead - now).max(0),
                _ => due - now,
            };
            return wait;
        }
        let plays = seg.playing && k >= 0;
        if plays && !self.playing {
            send(if k == 0 { 0xFA } else { 0xFB });
        } else if !plays && self.playing {
            send(0xFC);
        }
        self.playing = plays;
        send(0xF8);
        self.next = Some(k + 1);
        (seg.time_at((k + 1) as f64 / PPQ) - lead - now).max(0)
    }
}

/// The ALSA sequencer sink.
struct AlsaClock {
    api: SeqApi,
    seq: *mut c_void,
    client: i32,
    port: i32,
    hardware: bool,
    /// Only outputs whose names contain this (lower case).
    only: Option<String>,
    connected: Vec<(i32, i32)>,
}

// SAFETY: the sequencer handle is used by one thread at a time (the clock
// thread owns the sink).
unsafe impl Send for AlsaClock {}

impl AlsaClock {
    fn open(client_name: &str, hardware: bool, only: Option<String>) -> Result<AlsaClock, String> {
        let api = SeqApi::load().map_err(|e| format!("ALSA sequencer: {e}"))?;
        if api.output_direct.is_none() {
            return Err("ALSA sequencer: no snd_seq_event_output_direct".into());
        }
        let seq = api.open_client(client_name)?;
        let name = CString::new("clock out").unwrap_or_default();
        // SAFETY: seq is open.
        let (client, port) = unsafe {
            (
                (api.client_id)(seq),
                (api.create_simple_port)(
                    seq,
                    name.as_ptr(),
                    CAP_READ | CAP_SUBS_READ,
                    TYPE_MIDI_GENERIC | TYPE_APPLICATION,
                ),
            )
        };
        if port < 0 {
            // SAFETY: seq is open, closed once.
            unsafe { (api.close)(seq) };
            return Err(format!("ALSA sequencer: cannot create a port ({port})"));
        }
        Ok(AlsaClock {
            api,
            seq,
            client,
            port,
            hardware,
            only,
            connected: Vec::new(),
        })
    }

    /// The sequencer address of our port (tests subscribe to it).
    #[cfg(test)]
    fn address(&self) -> (i32, i32) {
        (self.client, self.port)
    }
}

impl ClockSink for AlsaClock {
    fn send(&mut self, byte: u8) {
        let type_ = match byte {
            0xF8 => EV_CLOCK,
            0xFA => EV_START,
            0xFB => EV_CONTINUE,
            0xFC => EV_STOP,
            _ => return,
        };
        let mut e = SeqEvent {
            type_,
            queue: 253, // SND_SEQ_QUEUE_DIRECT
            ..Default::default()
        };
        e.source = [0, self.port as u8];
        e.dest = [254, 253]; // the subscribers
        if let Some(f) = self.api.output_direct {
            // SAFETY: a complete event, seq open.
            unsafe { f(self.seq, &mut e) };
        }
    }

    fn housekeeping(&mut self) {
        if !self.hardware {
            return;
        }
        let Some(connect) = self.api.connect_to else {
            return;
        };
        let want: Vec<(i32, i32)> = self
            .api
            .scan(self.seq)
            .into_iter()
            .filter(|(client, _, cname, _, caps, hw)| {
                *hw && *client != self.client
                    && *client != 0
                    && caps & (CAP_WRITE | CAP_SUBS_WRITE) == (CAP_WRITE | CAP_SUBS_WRITE)
                    && cname != "Midi Through"
                    && !cname.starts_with("PipeWire-")
            })
            .filter(|(_, _, cname, pname, _, _)| match &self.only {
                Some(o) => {
                    cname.to_lowercase().contains(o.as_str())
                        || pname.to_lowercase().contains(o.as_str())
                }
                None => true,
            })
            .map(|(c, p, ..)| (c, p))
            .collect();
        // Unplugged ports took their subscription with them.
        self.connected.retain(|a| want.contains(a));
        for a in want {
            if !self.connected.contains(&a) {
                // SAFETY: seq is open.
                let rc = unsafe { connect(self.seq, self.port, a.0, a.1) };
                if rc >= 0 || rc == -libc::EBUSY {
                    self.connected.push(a);
                }
            }
        }
    }
}

/// The hardware MIDI outputs clock can go to, as "client: port" names.
pub fn outputs() -> Vec<String> {
    let Ok(api) = SeqApi::load() else {
        return Vec::new();
    };
    let Ok(seq) = api.open_client("NIRU clock list") else {
        return Vec::new();
    };
    let list = api
        .scan(seq)
        .into_iter()
        .filter(|(client, _, cname, _, caps, hw)| {
            *hw && *client != 0
                && caps & (CAP_WRITE | CAP_SUBS_WRITE) == (CAP_WRITE | CAP_SUBS_WRITE)
                && cname != "Midi Through"
                && !cname.starts_with("PipeWire-")
        })
        .map(|(_, _, cname, pname, _, _)| format!("{cname}: {pname}"))
        .collect();
    // SAFETY: opened above, closed once.
    unsafe { (api.close)(seq) };
    list
}

impl Drop for AlsaClock {
    fn drop(&mut self) {
        // SAFETY: closed once.
        unsafe { (self.api.close)(self.seq) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::Timeline;
    use std::sync::Mutex;
    use std::time::Duration;

    /// Run the clocker over simulated time: (byte, time) of everything sent.
    fn simulate(tl: &Timeline, from: i64, to: i64, lead: i64) -> Vec<(u8, i64)> {
        let mut c = Clocker::default();
        let mut out = Vec::new();
        let mut t = from;
        while t < to {
            let mut sent = Vec::new();
            let wait = c.step(true, Some(tl), t, lead, &mut |b| sent.push(b));
            out.extend(sent.into_iter().map(|b| (b, t)));
            t += wait.clamp(1, 10_000_000);
        }
        out
    }

    #[test]
    fn twenty_four_ticks_a_beat_on_the_timeline() {
        let tl = Timeline::new(120.0, 0);
        let out = simulate(&tl, 0, 2_000_000_000, 0);
        let ticks: Vec<i64> = out.iter().filter(|x| x.0 == 0xF8).map(|x| x.1).collect();
        // 120 BPM: 48 ticks a second, one every 20.8333 ms.
        assert_eq!(ticks.len(), 96, "{}", ticks.len());
        for (k, t) in ticks.iter().enumerate() {
            assert!(
                (t - tl.time_at(k as f64 / PPQ)).abs() <= 1,
                "tick {k} at {t}"
            );
        }
        // Stopped: no Start.
        assert!(!out.iter().any(|x| x.0 == 0xFA));
    }

    #[test]
    fn start_before_the_first_tick_and_stop_after() {
        let tl = Timeline::new(90.0, 0).started(1_000_000_000);
        let out = simulate(&tl, 0, 2_000_000_000, 5_000_000);
        let start = out.iter().position(|x| x.0 == 0xFA).expect("start");
        assert_eq!(out[start + 1].0, 0xF8);
        // Ticks run before the start too (an arpeggiator needs them), the
        // start goes `lead` before beat 0 is heard.
        assert!(start > 0);
        assert_eq!(out[start].1, 1_000_000_000 - 5_000_000);
        // The tick count after the start: 90 BPM for 1 s = 36 ticks.
        let after = out[start..].iter().filter(|x| x.0 == 0xF8).count();
        assert!((35..=37).contains(&after), "{after}");
        // Turning off while playing sends Stop.
        let mut c = Clocker::default();
        let mut sent = Vec::new();
        let _ = c.step(true, Some(&tl), 1_500_000_000, 0, &mut |b| sent.push(b));
        let _ = c.step(false, Some(&tl), 1_600_000_000, 0, &mut |b| sent.push(b));
        assert_eq!(sent.last(), Some(&0xFC));
        // Taking over in the middle: no Start.
        let mut c = Clocker::default();
        let mut sent = Vec::new();
        let _ = c.step(true, Some(&tl), 1_500_000_000, 0, &mut |b| sent.push(b));
        assert!(!sent.contains(&0xFA));
    }

    #[test]
    fn a_tempo_change_moves_the_next_tick() {
        let tl = Timeline::new(60.0, 0);
        let tl2 = tl.retempo(120.0, 500_000_000);
        let mut c = Clocker::default();
        let mut n = 0;
        let mut t = 0;
        while t < 1_500_000_000 {
            let cur = if t < 500_000_000 { tl } else { tl2 };
            let wait = c.step(true, Some(&cur), t, 0, &mut |b| {
                if b == 0xF8 {
                    n += 1;
                }
            });
            t += wait.clamp(1, 10_000_000);
        }
        // 0.5 s at 60 (12 ticks) + 1 s at 120 (48 ticks).
        assert!((59..=61).contains(&n), "{n}");
    }

    struct Collect(Arc<Mutex<Vec<(u8, i64)>>>);
    impl ClockSink for Collect {
        fn send(&mut self, byte: u8) {
            self.0.lock().unwrap().push((byte, now_ns()));
        }
    }

    /// The real thread: tick rate and how evenly ticks leave (the jitter
    /// is printed: `cargo test -p niruio --release clock_thread -- --nocapture`).
    #[test]
    fn clock_thread_tick_rate_and_jitter() {
        let shared = Shared::new();
        let t0 = now_ns();
        shared.test_set(&Timeline::new(120.0, t0), true, true);
        let got = Arc::new(Mutex::new(Vec::new()));
        let out = ClockOut::start(
            Box::new(Collect(got.clone())),
            shared.clone(),
            ClockMode::Leader,
        );
        std::thread::sleep(Duration::from_millis(1000));
        // Another app leads: Leader mode goes quiet.
        shared.test_set(&Timeline::new(120.0, t0), true, false);
        std::thread::sleep(Duration::from_millis(100));
        let n_lead = got.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(got.lock().unwrap().len(), n_lead, "sent while not leading");
        out.set_mode(ClockMode::Always);
        std::thread::sleep(Duration::from_millis(200));
        assert!(got.lock().unwrap().len() > n_lead + 5);
        drop(out);
        let v = got.lock().unwrap().clone();
        let tl = Timeline::new(120.0, t0);
        let ticks: Vec<i64> = v
            .iter()
            .take(n_lead)
            .filter(|x| x.0 == 0xF8)
            .map(|x| x.1)
            .collect();
        assert!(
            (44..=52).contains(&ticks.len()),
            "{} ticks in ~1 s",
            ticks.len()
        );
        // Each tick against its ideal time.
        let mut errs: Vec<i64> = ticks
            .iter()
            .map(|t| {
                let k = (tl.beat_at(*t) * PPQ).round();
                t - tl.time_at(k / PPQ)
            })
            .collect();
        errs.sort_unstable();
        let p50 = errs[errs.len() / 2];
        let max = errs.iter().map(|e| e.abs()).max().unwrap_or(0);
        eprintln!(
            "clock out: {} ticks, late p50 {:.1} us, worst {:.1} us",
            ticks.len(),
            p50 as f64 / 1e3,
            max as f64 / 1e3
        );
        // Generous for a loaded test machine; typically well under 0.2 ms.
        assert!(max < 3_000_000, "worst tick {max} ns off");
    }

    /// Through the ALSA sequencer into a MIDI input: the clock arrives at
    /// 24 ticks a beat. Skipped without /dev/snd/seq. Never connects to
    /// hardware.
    #[test]
    fn alsa_clock_reaches_a_midi_input() {
        if !std::path::Path::new("/dev/snd/seq").exists() || SeqApi::load().is_err() {
            eprintln!("no ALSA sequencer here: skipped");
            return;
        }
        let name = format!("niruio-clock-test-{}", std::process::id());
        let sink = match AlsaClock::open(&name, false, None) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("no sequencer client: {e}: skipped");
                return;
            }
        };
        let (client, port) = sink.address();
        let mut input = crate::midi::MidiIn::open("niruio-clock-test-in").unwrap();
        let mut reader = input.take_reader().unwrap();
        input.select(crate::midi::Selection::Port(format!("{name}: clock out")));
        let t = std::time::Instant::now();
        while !input
            .ports()
            .iter()
            .any(|p| p.client == client && p.port == port && p.connected)
        {
            assert!(t.elapsed() < Duration::from_secs(5), "never connected");
            std::thread::sleep(Duration::from_millis(10));
        }
        let shared = Shared::new();
        shared.test_set(&Timeline::new(150.0, now_ns()), true, true);
        let out = ClockOut::start(Box::new(sink), shared, ClockMode::Leader);
        std::thread::sleep(Duration::from_millis(1000));
        drop(out);
        std::thread::sleep(Duration::from_millis(50));
        let mut n = 0;
        while let Some(e) = reader.pop() {
            if e.data[0] == 0xF8 {
                n += 1;
            }
        }
        // 150 BPM: 60 ticks a second.
        assert!((55..=65).contains(&n), "{n} ticks");
    }
}

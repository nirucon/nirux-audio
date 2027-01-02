//! 1.17 perf gate: `nirudaw perf-gate`, the real-time release gate
//! (docs/NIRUDAW-DESIGN.md, "The perf gate").
//!
//! It answers one question the same way on every machine: does recording
//! stay free of dropouts while the desktop is busy? It runs the real audio
//! path (`nirudaw rtbench`, the heavy generated project with armed inputs
//! recording) at 128 frames (recording) and 256 (mixing) while a synthetic
//! desktop load runs beside it, and compares the callback times and the
//! dropouts with a threshold file (`gate/perf-gate.txt`). Exit 0 passes, 1
//! fails, 2 is a usage error, 3 (1.21) is INVALID: the real-time priority
//! limit was 0 (`ulimit -r`, a Tailscale SSH login), so no audio thread
//! could run real time and the numbers say nothing about the machine.
//!
//! The desktop load (`nirudaw perf-gate --child-load`, process name
//! `nirux-deskload`) is a separate process in the normal class, as a
//! browser or a mail program is: one thread per CPU, each in bursts (30 to
//! 250 ms busy, 20 to 300 ms idle, seeded so runs repeat) of random reads
//! and writes through a 64 MB buffer (the last-level cache is thrashed),
//! with page-fault storms (16 MB fresh memory touched and returned, the
//! kernel work of a new tab) and, with `--io`, a thread writing, syncing
//! and reading 32 MB files. Being a process of its own, studio mode's
//! shield (`niructl studio shield`) can lower it like any desktop program:
//! `--shield` does that for this run only (NIRUWM_SHIELD_ONLY_UNDER, so no
//! other process of the machine is touched).
//!
//! The REAPER-comparable mode (`--mode plain`): a plain JACK client (or the
//! built-in driver) whose callback runs a fixed amount of plain DSP on one
//! thread, biquad stages on 16 channels, calibrated before the load starts
//! to `--plain-share` (35 %) of the block at each size. That is how REAPER,
//! or any JACK program through PipeWire's JACK, looks to the system: one
//! real-time callback thread, no NIRUDAW worker pool. Both modes report
//! the same numbers, so the shield and the system tuning are measured the
//! same way for NIRUDAW and for REAPER-like clients.
//!
//! Each run is a child process (`rtbench --json` or `--child-plain`), so
//! the JACK client opens with its own `PIPEWIRE_LATENCY` and nothing of one
//! run stays in the next.

use super::rt::mono_ns;
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The built-in thresholds (`gate/perf-gate.txt` in the repository).
pub const DEFAULT_GATE: &str = include_str!("../../../../gate/perf-gate.txt");

/// One run's numbers (shares are of the block's time).
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Run {
    /// "engine" (NIRUDAW's audio path) or "plain" (one callback thread).
    pub mode: String,
    pub frames: usize,
    /// "desktop" (the synthetic desktop load) or "none".
    pub load: String,
    pub shield: bool,
    pub driver: String,
    pub audio_prio: i32,
    pub secs: f64,
    pub blocks: u64,
    pub p50: f64,
    pub p99: f64,
    pub p999: f64,
    pub max: f64,
    /// Callbacks longer than the block.
    pub over: u64,
    /// Deadline misses (built-in driver) or the device's xruns (JACK).
    pub misses: u64,
    /// The driver woke this late (us), p99 and max (built-in driver).
    pub wake_p99_us: f64,
    pub wake_max_us: f64,
    // 1.18 antic
    /// The engine rendered tracks ahead (`--anticipative`): slices the
    /// tracks ahead were silent for (the ring ran empty and the audio
    /// thread could not render it) and slices it rendered itself.
    pub anticipative: bool,
    pub ahead_underruns: u64,
    pub inline_fallbacks: u64,
    /// Threshold lines this run broke (empty: it passed).
    pub failed: Vec<String>,
}

/// The gate's report.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub version: String,
    pub host: String,
    pub cpu: String,
    /// 1.17: the host class the limits were chosen for (`host_class`).
    pub class: String,
    pub label: String,
    /// The CPU's governor and energy preference ("performance /
    /// performance"): a CPU that clocks down between blocks makes every
    /// number worse, and a run without the load look worse than one with
    /// it (the load keeps the clock up). Studio mode selects performance.
    pub power: String,
    pub runs: Vec<Run>,
    pub pass: bool,
    /// 1.21 perf: `RLIMIT_RTPRIO` (soft) of the gate, None unlimited.
    pub rtprio_limit: Option<i32>,
    /// 1.21 perf: the hard limit (whether the fix needs sudo).
    pub rtprio_hard_limit: Option<i32>,
    /// 1.21 perf: why the numbers do not count (the real-time priority
    /// limit is 0): the gate then neither passes nor fails (`INVALID`,
    /// exit 3).
    pub invalid: Vec<String>,
    /// 1.21 perf: what may have made the numbers worse without making
    /// them invalid (an animated screensaver running).
    pub warnings: Vec<String>,
}

impl Report {
    /// 1.21 perf: PASS, FAIL or INVALID.
    pub fn verdict(&self) -> &'static str {
        if !self.invalid.is_empty() {
            "INVALID"
        } else if self.pass {
            "PASS"
        } else {
            "FAIL"
        }
    }
}

/// 1.21 perf: the reasons a run with these real-time limits does not count.
pub fn invalid_reasons(rtprio_soft: Option<i32>) -> Vec<String> {
    if rtprio_soft == Some(0) {
        vec!["the real-time priority limit is 0 (ulimit -r)".into()]
    } else {
        Vec::new()
    }
}

/// The first CPU's governor and energy preference.
pub fn power_state(cpu: &Path) -> String {
    let rd = |f: &str| {
        std::fs::read_to_string(cpu.join("cpu0/cpufreq").join(f))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let (g, e) = (rd("scaling_governor"), rd("energy_performance_preference"));
    match (g.is_empty(), e.is_empty()) {
        (true, true) => "unknown".into(),
        (false, true) => format!("governor {g}"),
        (true, false) => format!("energy preference {e}"),
        (false, false) => format!("governor {g}, energy preference {e}"),
    }
}

// ── Thresholds ───────────────────────────────────────────────────────────

/// One limit: `MODE.FRAMES.KEY = VALUE` (MODE and FRAMES may be `*`).
#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    /// 1.17: the host class it is for (`smt`, `nosmt`; `*`: every host).
    pub class: String,
    pub mode: String,
    pub frames: String,
    pub key: String,
    pub value: f64,
}

/// `key = value` lines, `#` comments; keys `[CLASS:]MODE.FRAMES.NAME`
/// where NAME is p50, p99, p999, max (shares, 0.5 = half the block), over,
/// misses (counts per minute of playing) or wake_p99_us, and CLASS (1.17)
/// a host class ([`host_class`]: `smt` or `nosmt`).
pub const CLASSES: &[&str] = &["smt", "nosmt"];

/// 1.17: the host class for per-class limits: `smt` when the cores have
/// two threads each (othala, urdr), `nosmt` when they have one (studio,
/// the i5-8500): there the audio thread owns its core alone and every
/// worker shares its core with whatever else runs.
pub fn host_class(cores: usize, threads: usize) -> &'static str {
    if threads > cores {
        "smt"
    } else {
        "nosmt"
    }
}

/// This machine's class.
pub fn machine_class() -> &'static str {
    let p = crate::engine::topo::machine().plan(None);
    host_class(p.cores, p.threads)
}

pub fn parse_gate(text: &str) -> Result<Vec<Limit>, String> {
    let mut v = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let bad = |why: &str| format!("line {}: {why}: {line}", n + 1);
        let (k, val) = line.split_once('=').ok_or_else(|| bad("no ="))?;
        let (class, k) = match k.trim().split_once(':') {
            Some((c, rest)) => {
                if !CLASSES.contains(&c.trim()) {
                    return Err(bad("CLASS is smt or nosmt"));
                }
                (c.trim(), rest)
            }
            None => ("*", k),
        };
        let parts: Vec<&str> = k.trim().split('.').collect();
        let [mode, frames, key] = parts[..] else {
            return Err(bad("the key is not MODE.FRAMES.NAME"));
        };
        if !matches!(mode, "engine" | "plain" | "*") {
            return Err(bad("MODE is engine, plain or *"));
        }
        if frames != "*" && frames.parse::<usize>().is_err() {
            return Err(bad("FRAMES is a number or *"));
        }
        if !matches!(
            key,
            "p50"
                | "p99"
                | "p999"
                | "max"
                | "over"
                | "misses"
                | "wake_p99_us"
                | "ahead_underruns"
                | "inline_fallbacks"
        ) {
            return Err(bad("unknown NAME"));
        }
        let value: f64 = val.trim().parse().map_err(|_| bad("not a number"))?;
        v.push(Limit {
            class: class.into(),
            mode: mode.into(),
            frames: frames.into(),
            key: key.into(),
            value,
        });
    }
    Ok(v)
}

/// The limits a run breaks on this machine ([`judge_as`]).
pub fn judge(run: &Run, limits: &[Limit]) -> Vec<String> {
    judge_as(run, limits, machine_class())
}

/// The limits a run breaks on a host of `class`. The most specific limit
/// for a key wins (a class's over every host's, then MODE.FRAMES over
/// MODE.* over *.FRAMES over *.*). Counts are per minute of playing.
pub fn judge_as(run: &Run, limits: &[Limit], class: &str) -> Vec<String> {
    let fr = run.frames.to_string();
    let rank = |l: &Limit| -> Option<u8> {
        let c = l.class == class;
        let m = l.mode == run.mode;
        let f = l.frames == fr;
        if (!c && l.class != "*") || (!m && l.mode != "*") || (!f && l.frames != "*") {
            return None;
        }
        Some(u8::from(c) * 4 + u8::from(m) * 2 + u8::from(f))
    };
    let mut best: Vec<(&str, u8, &Limit)> = Vec::new();
    for l in limits {
        let Some(r) = rank(l) else { continue };
        match best.iter_mut().find(|b| b.0 == l.key) {
            Some(b) if b.1 <= r => *b = (&l.key, r, l),
            Some(_) => {}
            None => best.push((&l.key, r, l)),
        }
    }
    let per_min = |n: u64| n as f64 * 60.0 / run.secs.max(1.0);
    let mut out = Vec::new();
    for (key, _, l) in best {
        let (have, show) = match key {
            "p50" => (run.p50, format!("{:.1}%", run.p50 * 100.0)),
            "p99" => (run.p99, format!("{:.1}%", run.p99 * 100.0)),
            "p999" => (run.p999, format!("{:.1}%", run.p999 * 100.0)),
            "max" => (run.max, format!("{:.1}%", run.max * 100.0)),
            "over" => (per_min(run.over), format!("{:.1}/min", per_min(run.over))),
            "misses" => (
                per_min(run.misses),
                format!("{:.1}/min", per_min(run.misses)),
            ),
            "wake_p99_us" => (run.wake_p99_us, format!("{:.0} us", run.wake_p99_us)),
            // 1.18 antic: judged only for runs that render ahead.
            "ahead_underruns" if run.anticipative => (
                per_min(run.ahead_underruns),
                format!("{:.1}/min", per_min(run.ahead_underruns)),
            ),
            "inline_fallbacks" if run.anticipative => (
                per_min(run.inline_fallbacks),
                format!("{:.1}/min", per_min(run.inline_fallbacks)),
            ),
            _ => continue,
        };
        if have > l.value + 1e-9 {
            out.push(format!(
                "{} {key} {show} > {}",
                if l.mode == "*" { "*" } else { &l.mode },
                l.value
            ));
        }
    }
    out
}

// ── The desktop load ─────────────────────────────────────────────────────

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo).max(1)
    }
}

fn name_thread(name: &std::ffi::CStr) {
    // SAFETY: names the calling thread from a NUL-terminated string.
    unsafe { libc::prctl(libc::PR_SET_NAME, name.as_ptr()) };
}

/// The load's options.
#[derive(Clone, Debug)]
pub struct LoadOpts {
    pub secs: f64,
    pub threads: usize,
    pub seed: u64,
    /// A folder for the IO burst thread (None: no IO).
    pub io: Option<PathBuf>,
}

/// The desktop load, in this process, until `secs` pass or `stop`.
pub fn desktop_load(o: &LoadOpts, stop: &Arc<AtomicBool>) {
    name_thread(c"nirux-deskload");
    let until = Instant::now() + Duration::from_secs_f64(o.secs);
    // One shared 64 MB buffer: larger than any last-level cache here.
    const WORDS: usize = 8 << 20;
    let buf: Arc<Vec<AtomicU64>> = Arc::new((0..WORDS).map(|i| AtomicU64::new(i as u64)).collect());
    let mut hs = Vec::new();
    for k in 0..o.threads.max(1) {
        let (buf, stop) = (buf.clone(), stop.clone());
        let seed = o.seed.wrapping_add(k as u64 * 7919);
        hs.push(std::thread::spawn(move || {
            name_thread(c"deskload");
            let mut r = Lcg(seed);
            let mut x = seed;
            while !stop.load(Ordering::Relaxed) && Instant::now() < until {
                let busy = Duration::from_millis(r.range(30, 250));
                let t = Instant::now();
                if r.range(0, 100) < 30 {
                    // A page-fault storm: 16 MB of fresh memory.
                    let mut v = vec![0u8; 16 << 20];
                    for p in v.iter_mut().step_by(4096) {
                        *p = x as u8;
                    }
                    std::hint::black_box(&v);
                    drop(v);
                }
                while t.elapsed() < busy {
                    for _ in 0..4096 {
                        let i = (r.next() as usize) % WORDS;
                        let v = buf[i].load(Ordering::Relaxed);
                        x = x.wrapping_mul(31).wrapping_add(v);
                        buf[i].store(x, Ordering::Relaxed);
                    }
                }
                std::thread::sleep(Duration::from_millis(r.range(20, 300)));
            }
            std::hint::black_box(x);
        }));
    }
    if let Some(dir) = o.io.clone() {
        let stop = stop.clone();
        hs.push(std::thread::spawn(move || {
            name_thread(c"deskload-io");
            let block = vec![0x5au8; 1 << 20];
            let mut n = 0u64;
            while !stop.load(Ordering::Relaxed) && Instant::now() < until {
                use std::io::Write;
                let f = dir.join(format!("deskload-{}-{n}.bin", std::process::id()));
                n += 1;
                if let Ok(mut w) = std::fs::File::create(&f) {
                    for _ in 0..32 {
                        let _ = w.write_all(&block);
                    }
                    let _ = w.sync_all();
                }
                if let Ok(mut rd) = std::fs::File::open(&f) {
                    let mut sink = vec![0u8; 1 << 20];
                    while rd.read(&mut sink).map(|k| k > 0).unwrap_or(false) {}
                }
                let _ = std::fs::remove_file(&f);
                std::thread::sleep(Duration::from_millis(700));
            }
        }));
    }
    for h in hs {
        let _ = h.join();
    }
}

// ── The plain client ─────────────────────────────────────────────────────

const PLAIN_CH: usize = 16;

/// A biquad chain: `stages` low-pass sections on each of 16 channels.
struct Plain {
    stages: usize,
    z: Vec<[f32; 2]>,
    buf: Vec<f32>,
}

impl Plain {
    fn new(stages: usize, frames: usize) -> Plain {
        Plain {
            stages: stages.max(1),
            z: vec![[0.0; 2]; PLAIN_CH * stages.max(1)],
            buf: vec![0.0; frames.max(16)],
        }
    }

    /// One block of DSP on `input` (frames long).
    fn block(&mut self, input: &[f32]) -> f32 {
        let (b0, b1, b2, a1, a2) = (0.0675f32, 0.135, 0.0675, -1.143, 0.413);
        let n = input.len().min(self.buf.len());
        let mut acc = 0.0f32;
        for ch in 0..PLAIN_CH {
            self.buf[..n].copy_from_slice(&input[..n]);
            for s in 0..self.stages {
                let z = &mut self.z[ch * self.stages + s];
                for v in &mut self.buf[..n] {
                    let x = *v;
                    let y = b0 * x + z[0];
                    z[0] = b1 * x - a1 * y + z[1];
                    z[1] = b2 * x - a2 * y;
                    *v = y;
                }
            }
            acc += self.buf[n / 2];
        }
        acc
    }
}

/// How many stages fill `share` of a `frames` block at 48 kHz, measured
/// on this thread now (the load has not started yet).
pub fn calibrate(frames: usize, share: f64) -> usize {
    let input: Vec<f32> = (0..frames)
        .map(|i| ((i * 37) % 101) as f32 / 101.0 - 0.5)
        .collect();
    let mut p = Plain::new(8, frames);
    for _ in 0..200 {
        std::hint::black_box(p.block(&input));
    }
    let t = Instant::now();
    let reps = 400;
    for _ in 0..reps {
        std::hint::black_box(p.block(&input));
    }
    let per_stage = t.elapsed().as_nanos() as f64 / reps as f64 / 8.0;
    let budget = frames as f64 * 1e9 / 48_000.0;
    ((budget * share / per_stage.max(1.0)).round() as usize).clamp(1, 100_000)
}

/// Callback durations, written by the audio thread only.
struct Times {
    ns: Vec<AtomicU32>,
    n: AtomicUsize,
    wake: Vec<AtomicU32>,
    misses: AtomicU64,
    prio: AtomicU32,
}

impl Times {
    fn new(cap: usize) -> Arc<Times> {
        Arc::new(Times {
            ns: (0..cap).map(|_| AtomicU32::new(0)).collect(),
            n: AtomicUsize::new(0),
            wake: (0..cap).map(|_| AtomicU32::new(0)).collect(),
            misses: AtomicU64::new(0),
            prio: AtomicU32::new(0),
        })
    }

    fn push(&self, ns: u64, wake: u64) {
        let k = self.n.load(Ordering::Relaxed);
        if k < self.ns.len() {
            self.ns[k].store(ns.min(u32::MAX as u64) as u32, Ordering::Relaxed);
            self.wake[k].store(wake.min(u32::MAX as u64) as u32, Ordering::Relaxed);
            self.n.store(k + 1, Ordering::Release);
        }
    }
}

fn own_prio() -> u32 {
    // SAFETY: plain queries of the calling thread.
    unsafe {
        let pol = libc::sched_getscheduler(0) & !libc::SCHED_RESET_ON_FORK;
        if pol == libc::SCHED_FIFO || pol == libc::SCHED_RR {
            let mut p = libc::sched_param { sched_priority: 0 };
            libc::sched_getparam(0, &mut p);
            p.sched_priority.max(0) as u32
        } else {
            0
        }
    }
}

struct PlainSource {
    dsp: Plain,
    input: Vec<f32>,
    t: Arc<Times>,
    measuring: Arc<AtomicBool>,
    first: bool,
}

impl niruio::multi::MultiSource for PlainSource {
    fn render(&mut self, inputs: &[&[f32]], outputs: [&mut [f32]; 4]) {
        let t0 = mono_ns();
        if self.first {
            self.first = false;
            self.t.prio.store(own_prio(), Ordering::Relaxed);
        }
        let _ = inputs;
        let n = outputs[0].len().min(self.input.len());
        std::hint::black_box(self.dsp.block(&self.input[..n]));
        // Silent: a benchmark never plays through the speakers.
        for o in outputs {
            o.fill(0.0);
        }
        if self.measuring.load(Ordering::Relaxed) {
            self.t.push(mono_ns() - t0, 0);
        }
    }
}

fn set_fifo(prio: i32) -> bool {
    if prio <= 0 {
        return false;
    }
    let p = libc::sched_param {
        sched_priority: prio,
    };
    // SAFETY: plain call on this thread.
    unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO | libc::SCHED_RESET_ON_FORK, &p) == 0 }
}

fn sleep_until(ns: u64) {
    let ts = libc::timespec {
        tv_sec: (ns / 1_000_000_000) as libc::time_t,
        tv_nsec: (ns % 1_000_000_000) as libc::c_long,
    };
    // SAFETY: a valid timespec; EINTR just wakes early.
    unsafe {
        libc::clock_nanosleep(
            libc::CLOCK_MONOTONIC,
            libc::TIMER_ABSTIME,
            &ts,
            std::ptr::null_mut(),
        )
    };
}

/// The plain client's options.
#[derive(Clone, Debug)]
pub struct PlainOpts {
    pub frames: usize,
    pub stages: usize,
    pub secs: f64,
    pub warm: f64,
    pub jack: bool,
    pub prio: i32,
}

fn quantile(v: &mut [u32], q: f64) -> u32 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// Run the plain client; its numbers as a `Run` (mode "plain").
pub fn run_plain(o: &PlainOpts) -> Result<Run, String> {
    let blocks = ((o.warm + o.secs + 2.0) * 48_000.0 / o.frames as f64) as usize + 64;
    let t = Times::new(blocks);
    let measuring = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    enum Dev {
        Own(std::thread::JoinHandle<()>),
        Jack(Box<niruio::multi::MultiOutput>),
    }
    let mut budget = o.frames as f64 * 1e9 / 48_000.0;
    let dev = if o.jack {
        let mo = niruio::multi::MultiOptions {
            rate: 48_000,
            client_name: "nirudaw-perfgate".into(),
            backend: niruio::audio::Backend::Jack,
            buffer_frames: Some(o.frames as u32),
            jack_lib: std::env::var("NIRUDAW_LIBJACK").ok(),
            ..Default::default()
        };
        let src = PlainSource {
            dsp: Plain::new(o.stages, 4096),
            input: (0..4096)
                .map(|i| ((i * 37) % 101) as f32 / 101.0 - 0.5)
                .collect(),
            t: t.clone(),
            measuring: measuring.clone(),
            first: true,
        };
        let m = niruio::multi::MultiOutput::open(&mo, Box::new(src))?;
        budget = m.buffer_frames().max(1) as f64 * 1e9 / 48_000.0;
        Dev::Jack(Box::new(m))
    } else {
        let (t2, m2, s2, o2) = (t.clone(), measuring.clone(), stop.clone(), o.clone());
        Dev::Own(
            std::thread::Builder::new()
                .name("perfgate-audio".into())
                .spawn(move || {
                    set_fifo(o2.prio);
                    t2.prio.store(own_prio(), Ordering::Relaxed);
                    let mut dsp = Plain::new(o2.stages, o2.frames);
                    let input: Vec<f32> = (0..o2.frames)
                        .map(|i| ((i * 37) % 101) as f32 / 101.0 - 0.5)
                        .collect();
                    let period = (o2.frames as f64 * 1e9 / 48_000.0) as u64;
                    let mut next = mono_ns() + period;
                    while !s2.load(Ordering::Relaxed) {
                        sleep_until(next);
                        let woke = mono_ns();
                        std::hint::black_box(dsp.block(&input));
                        let end = mono_ns();
                        if m2.load(Ordering::Relaxed) {
                            t2.push(end - woke, woke.saturating_sub(next));
                            if end > next + period {
                                t2.misses.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        if end > next + period {
                            next = end + period;
                        } else {
                            next += period;
                        }
                    }
                })
                .map_err(|e| e.to_string())?,
        )
    };
    let (driver, frames) = match &dev {
        Dev::Jack(m) => (
            format!("{} {}", m.backend_name(), m.device()),
            m.buffer_frames() as usize,
        ),
        Dev::Own(_) => (format!("built-in driver, SCHED_FIFO {}", o.prio), o.frames),
    };
    std::thread::sleep(Duration::from_secs_f64(o.warm));
    let x0 = match &dev {
        Dev::Jack(m) => m.xruns(),
        Dev::Own(_) => 0,
    };
    measuring.store(true, Ordering::SeqCst);
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_secs_f64(o.secs));
    measuring.store(false, Ordering::SeqCst);
    let secs = t0.elapsed().as_secs_f64();
    let misses = match &dev {
        Dev::Jack(m) => m.xruns().saturating_sub(x0),
        Dev::Own(_) => t.misses.load(Ordering::Relaxed),
    };
    match dev {
        Dev::Own(h) => {
            stop.store(true, Ordering::SeqCst);
            let _ = h.join();
        }
        Dev::Jack(m) => drop(m),
    }
    let n = t.n.load(Ordering::Acquire);
    let mut ns: Vec<u32> = t.ns[..n]
        .iter()
        .map(|a| a.load(Ordering::Relaxed))
        .collect();
    let mut wake: Vec<u32> = t.wake[..n]
        .iter()
        .map(|a| a.load(Ordering::Relaxed))
        .collect();
    let over = ns.iter().filter(|&&v| v as f64 > budget).count() as u64;
    let share = |v: u32| (v as f64 / budget * 1000.0).round() / 1000.0;
    let r1 = |x: f64| (x * 10.0).round() / 10.0;
    Ok(Run {
        mode: "plain".into(),
        frames,
        driver,
        audio_prio: t.prio.load(Ordering::Relaxed) as i32,
        secs: r1(secs),
        blocks: n as u64,
        p50: share(quantile(&mut ns, 0.5)),
        p99: share(quantile(&mut ns, 0.99)),
        p999: share(quantile(&mut ns, 0.999)),
        max: share(quantile(&mut ns, 1.0)),
        over,
        misses,
        wake_p99_us: if o.jack {
            0.0
        } else {
            r1(quantile(&mut wake, 0.99) as f64 / 1000.0)
        },
        wake_max_us: if o.jack {
            0.0
        } else {
            r1(quantile(&mut wake, 1.0) as f64 / 1000.0)
        },
        ..Run::default()
    })
}

// ── Reading rtbench's report ─────────────────────────────────────────────

/// The engine run's numbers from `rtbench --json` output.
pub fn engine_run(json: &str) -> Result<Run, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("rtbench: {e}"))?;
    let p = &v["playing"];
    let b = &p["blocks"];
    let f = |x: &serde_json::Value| x.as_f64().unwrap_or(0.0);
    let u = |x: &serde_json::Value| x.as_u64().unwrap_or(0);
    let wake = p["wake_us"].as_array().cloned().unwrap_or_default();
    let w = |k: usize| wake.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
    Ok(Run {
        mode: "engine".into(),
        frames: u(&v["frames"]) as usize,
        driver: v["driver"].as_str().unwrap_or("").into(),
        audio_prio: v["audio_prio"].as_i64().unwrap_or(0) as i32,
        secs: f(&p["secs"]),
        blocks: u(&b["count"]),
        p50: f(&b["p50"]),
        p99: f(&b["p99"]),
        p999: f(&b["p999"]),
        max: f(&b["max"]),
        over: u(&b["over"]),
        misses: u(&p["misses"]),
        wake_p99_us: w(1),
        wake_max_us: w(2),
        anticipative: p["ahead"]["on"].as_bool().unwrap_or(false),
        ahead_underruns: u(&p["ahead"]["underruns"]),
        inline_fallbacks: u(&p["ahead"]["inline_fallbacks"]),
        ..Run::default()
    })
}

// ── The gate ─────────────────────────────────────────────────────────────

/// The gate's options.
#[derive(Clone, Debug)]
pub struct Opts {
    pub frames: Vec<usize>,
    pub modes: Vec<String>,
    pub secs: f64,
    pub warm: f64,
    pub jack: bool,
    pub load: bool,
    /// Also run each case without the load (the baseline).
    pub baseline: bool,
    pub io: bool,
    pub shield: bool,
    pub niructl: String,
    pub plain_share: f64,
    pub gate: Option<PathBuf>,
    pub json: Option<PathBuf>,
    pub label: String,
    pub prio: i32,
    pub seed: u64,
    /// 1.18 antic: the engine runs render ahead this many ms (None: off).
    pub ahead_ms: Option<u32>,
}

impl Default for Opts {
    fn default() -> Opts {
        Opts {
            frames: vec![128, 256],
            modes: vec!["engine".into(), "plain".into()],
            secs: 20.0,
            warm: 3.0,
            jack: false,
            load: true,
            baseline: false,
            io: false,
            shield: false,
            niructl: "niructl".into(),
            plain_share: 0.35,
            gate: None,
            json: None,
            label: String::new(),
            prio: 83,
            seed: 1,
            ahead_ms: None,
        }
    }
}

fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("nirudaw"))
}

fn child_env(cmd: &mut Command, o: &Opts, frames: usize) {
    if o.jack {
        // PipeWire's JACK: ask for the size and force the graph to it
        // for as long as this client runs (another client asking for a
        // smaller one would otherwise win, as studio mode's force does).
        cmd.env("PIPEWIRE_LATENCY", format!("{frames}/48000"))
            .env("PIPEWIRE_QUANTUM", format!("{frames}/48000"));
    }
}

fn start_load(o: &Opts, secs: f64, dir: &Path) -> Option<Child> {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(exe());
    // The desktop load is named as a desktop program, not as NIRUDAW, so
    // the shield treats it as one.
    c.arg0("nirux-deskload")
        .args(["perf-gate", "--child-load", "--secs", &format!("{secs:.1}")])
        .args(["--seed", &o.seed.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    if o.io {
        c.arg("--io").arg(dir);
    }
    c.spawn().ok()
}

fn shield(o: &Opts, what: &str, state: &Path) -> Result<String, String> {
    let out = Command::new(&o.niructl)
        .args(["studio", "shield", what])
        .env("NIRUWM_SHIELD_ONLY_UNDER", std::process::id().to_string())
        .env("NIRUWM_SHIELD_STATE", state)
        .output()
        .map_err(|e| format!("{}: {e}", o.niructl))?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() {
        Ok(text)
    } else {
        Err(format!(
            "niructl studio shield {what}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

fn one(
    o: &Opts,
    mode: &str,
    frames: usize,
    load: bool,
    stages: usize,
    dir: &Path,
) -> Result<Run, String> {
    let total = o.warm + o.secs + 8.0;
    let mut load_child = if load {
        start_load(o, total, dir)
    } else {
        None
    };
    if load && load_child.is_none() {
        return Err("the desktop load did not start".into());
    }
    let state = dir.join("shield.state");
    let mut shield_note = None;
    if load && o.shield {
        // The load's threads exist after a moment.
        std::thread::sleep(Duration::from_millis(300));
        shield_note = Some(shield(o, "apply", &state)?);
    }
    let mut c = Command::new(exe());
    if mode == "engine" {
        c.args(["rtbench", "--json", "--frames", &frames.to_string()])
            .args(["--secs", &o.secs.to_string(), "--warm", &o.warm.to_string()])
            .args(["--idle", "1", "--prio", &o.prio.to_string()]);
        if o.jack {
            c.arg("--jack");
        }
        if let Some(ms) = o.ahead_ms {
            c.args(["--ahead-ms", &ms.to_string()]);
        }
    } else {
        c.args([
            "perf-gate",
            "--child-plain",
            "--frames",
            &frames.to_string(),
        ])
        .args([
            "--stages",
            &stages.to_string(),
            "--secs",
            &o.secs.to_string(),
        ])
        .args(["--warm", &o.warm.to_string(), "--prio", &o.prio.to_string()]);
        if o.jack {
            c.arg("--jack");
        }
    }
    child_env(&mut c, o, frames);
    c.env("TMPDIR", dir)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit());
    let out = c.output().map_err(|e| e.to_string());
    if let Some(ch) = load_child.as_mut() {
        // SAFETY: a signal to our own child.
        unsafe { libc::kill(ch.id() as libc::pid_t, libc::SIGTERM) };
        let _ = ch.wait();
    }
    if shield_note.is_some() {
        let _ = shield(o, "restore", &state);
    }
    let out = out?;
    if !out.status.success() {
        return Err(format!("the {mode} run at {frames} failed"));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut run = if mode == "engine" {
        engine_run(&text)?
    } else {
        serde_json::from_str::<serde_json::Value>(&text)
            .map_err(|e| e.to_string())
            .and_then(|v| serde_json::from_value::<RunIn>(v).map_err(|e| e.to_string()))?
            .into()
    };
    run.load = if load { "desktop" } else { "none" }.into();
    run.shield = load && o.shield;
    Ok(run)
}

/// `Run` read back from a child (serde needs Deserialize; `Run` only
/// serialises, so the plain child's JSON comes in through this).
#[derive(serde::Deserialize)]
struct RunIn {
    mode: String,
    frames: usize,
    driver: String,
    audio_prio: i32,
    secs: f64,
    blocks: u64,
    p50: f64,
    p99: f64,
    p999: f64,
    max: f64,
    over: u64,
    misses: u64,
    wake_p99_us: f64,
    wake_max_us: f64,
}

impl From<RunIn> for Run {
    fn from(r: RunIn) -> Run {
        Run {
            mode: r.mode,
            frames: r.frames,
            driver: r.driver,
            audio_prio: r.audio_prio,
            secs: r.secs,
            blocks: r.blocks,
            p50: r.p50,
            p99: r.p99,
            p999: r.p999,
            max: r.max,
            over: r.over,
            misses: r.misses,
            wake_p99_us: r.wake_p99_us,
            wake_max_us: r.wake_max_us,
            ..Run::default()
        }
    }
}

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Run the gate: every mode at every size, with the load (and without it
/// with `baseline`).
pub fn run(o: &Opts, limits: &[Limit]) -> Result<Report, String> {
    // 1.21 perf: loud at the start, so a run that cannot count is stopped
    // before it takes minutes.
    let (rt_soft, rt_hard) = crate::engine::pool::rtprio_limits();
    if let Some(w) = super::bench::rtprio_warning(rt_soft, rt_hard) {
        eprintln!("{w}WARNING: the perf gate marks this run INVALID.");
    }
    let mut warnings = Vec::new();
    if let Some(w) = super::bench::screensaver_note() {
        eprint!("{w}");
        warnings.push(w.trim_start_matches("WARNING: ").trim().to_string());
    }
    let dir = std::env::temp_dir().join(format!("nirudaw-perfgate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Calibrated now, before any load runs.
    let stages: Vec<(usize, usize)> = o
        .frames
        .iter()
        .map(|&f| (f, calibrate(f, o.plain_share)))
        .collect();
    let mut runs = Vec::new();
    let mut result = Ok(());
    'all: for &frames in &o.frames {
        for mode in &o.modes {
            let st = stages.iter().find(|s| s.0 == frames).map_or(1, |s| s.1);
            let loads: &[bool] = match (o.load, o.baseline) {
                (true, true) => &[false, true],
                (true, false) => &[true],
                (false, _) => &[false],
            };
            for &load in loads {
                match one(o, mode, frames, load, st, &dir) {
                    Ok(mut r) => {
                        if load || !o.load {
                            r.failed = judge(&r, limits);
                        }
                        eprintln!("{}", line(&r));
                        runs.push(r);
                    }
                    Err(e) => {
                        result = Err(e);
                        break 'all;
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    result?;
    let pass = runs.iter().all(|r| r.failed.is_empty());
    Ok(Report {
        version: env!("CARGO_PKG_VERSION").into(),
        host: hostname(),
        cpu: crate::engine::topo::machine().plan(None).summary(),
        class: machine_class().into(),
        label: o.label.clone(),
        power: power_state(Path::new("/sys/devices/system/cpu")),
        runs,
        pass,
        rtprio_limit: rt_soft,
        rtprio_hard_limit: rt_hard,
        invalid: invalid_reasons(rt_soft),
        warnings,
    })
}

/// One run in words.
pub fn line(r: &Run) -> String {
    let pc = |x: f64| format!("{:5.1}%", x * 100.0);
    format!(
        "{:<6}{} {:>4} load {:<7}{} p50 {} p99 {} p99.9 {} max {} over {:>3} misses {:>3} prio {:>2} {}{}",
        r.mode,
        if r.anticipative {
            format!(" ahead(underruns {} inline {})", r.ahead_underruns, r.inline_fallbacks)
        } else {
            String::new()
        },
        r.frames,
        r.load,
        if r.shield { " shield" } else { "       " },
        pc(r.p50),
        pc(r.p99),
        pc(r.p999),
        pc(r.max),
        r.over,
        r.misses,
        r.audio_prio,
        if r.failed.is_empty() { "ok" } else { "FAIL: " },
        r.failed.join("; ")
    )
}

/// The report in words.
pub fn text(r: &Report) -> String {
    let mut s = format!(
        "NIRUDAW {} perf gate on {}{}\ncpu: {} (limits for class {})\n",
        r.version,
        r.host,
        if r.label.is_empty() {
            String::new()
        } else {
            format!(" ({})", r.label)
        },
        r.cpu,
        r.class
    );
    if let Some(d) = r.runs.first().map(|x| x.driver.clone()) {
        s += &format!("driver: {d}\n");
    }
    s += &format!("power: {}", r.power);
    if !r.power.contains("performance") && r.power != "unknown" {
        s += " (the CPUs clock down between blocks: studio mode selects performance; runs without the load look worse)";
    }
    s += "\n";
    s += &format!(
        "real time: limit {}\n",
        r.rtprio_limit
            .map_or("unlimited".to_string(), |l| l.to_string())
    );
    if let Some(w) = super::bench::rtprio_warning(r.rtprio_limit, r.rtprio_hard_limit) {
        s += &w;
    }
    for w in &r.warnings {
        s += &format!("WARNING: {w}\n");
    }
    for run in &r.runs {
        s += &line(run);
        s += "\n";
    }
    if r.invalid.is_empty() {
        s += &format!("perf gate: {}\n", r.verdict());
    } else {
        s += &format!("perf gate: INVALID ({})\n", r.invalid.join("; "));
    }
    s
}

/// `nirudaw perf-gate ...`.
pub fn cli(args: &[String]) -> i32 {
    const USAGE: &str = "perf-gate [--frames 128,256] [--mode engine|plain|both] [--secs S] [--warm S] [--jack] [--anticipative] [--ahead-ms MS] [--no-load] [--baseline] [--io] [--shield] [--niructl PATH] [--plain-share X] [--prio N] [--gate FILE] [--json FILE] [--label TEXT]";
    if args.first().map(String::as_str) == Some("--child-load") {
        return child_load(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("--child-plain") {
        return child_plain(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("--child-calibrate") {
        // 1.17: the plain client's stages for `--frames N` (and
        // `--plain-share X`), for tools/reaper-compare.sh.
        let mut frames = 128usize;
        let mut share = Opts::default().plain_share;
        let mut it = args[1..].iter();
        while let Some(a) = it.next() {
            let v = it.next().and_then(|v| v.parse::<f64>().ok());
            match (a.as_str(), v) {
                ("--frames", Some(v)) if v >= 1.0 => frames = v as usize,
                ("--plain-share", Some(v)) if v > 0.0 && v < 1.0 => share = v,
                _ => return 2,
            }
        }
        println!("{}", calibrate(frames, share));
        return 0;
    }
    let mut o = Opts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned();
        let ok = match a.as_str() {
            "--frames" => val().map(|v| {
                o.frames = v
                    .split(',')
                    .filter_map(|x| x.trim().parse::<usize>().ok())
                    .map(|x| x.clamp(16, 4096))
                    .collect();
            }),
            "--mode" => val().and_then(|v| match v.as_str() {
                "both" => {
                    o.modes = vec!["engine".into(), "plain".into()];
                    Some(())
                }
                "engine" | "plain" => {
                    o.modes = vec![v];
                    Some(())
                }
                _ => None,
            }),
            "--secs" => val()
                .and_then(|v| v.parse::<f64>().ok())
                .map(|v| o.secs = v.max(2.0)),
            "--warm" => val()
                .and_then(|v| v.parse::<f64>().ok())
                .map(|v| o.warm = v.max(0.0)),
            "--prio" => val()
                .and_then(|v| v.parse::<i32>().ok())
                .map(|v| o.prio = v.clamp(0, 99)),
            "--plain-share" => val()
                .and_then(|v| v.parse::<f64>().ok())
                .map(|v| o.plain_share = v.clamp(0.01, 0.95)),
            "--seed" => val()
                .and_then(|v| v.parse::<u64>().ok())
                .map(|v| o.seed = v),
            "--gate" => val().map(|v| o.gate = Some(PathBuf::from(v))),
            "--json" => val().map(|v| o.json = Some(PathBuf::from(v))),
            "--label" => val().map(|v| o.label = v),
            "--niructl" => val().map(|v| o.niructl = v),
            "--jack" => {
                o.jack = true;
                Some(())
            }
            // 1.18 antic
            "--anticipative" => {
                o.ahead_ms = Some(o.ahead_ms.unwrap_or(crate::engine::ahead::DEFAULT_MS));
                Some(())
            }
            "--ahead-ms" => val()
                .and_then(|v| v.parse::<u32>().ok())
                .map(|v| o.ahead_ms = Some(v.clamp(10, 1000))),
            "--no-load" => {
                o.load = false;
                Some(())
            }
            "--baseline" => {
                o.baseline = true;
                Some(())
            }
            "--io" => {
                o.io = true;
                Some(())
            }
            "--shield" => {
                o.shield = true;
                Some(())
            }
            _ => None,
        };
        if ok.is_none() || o.frames.is_empty() {
            eprintln!("usage: nirudaw {USAGE}");
            return 2;
        }
    }
    let text_gate = match &o.gate {
        Some(p) => match std::fs::read_to_string(p) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("nirudaw perf-gate: {}: {e}", p.display());
                return 2;
            }
        },
        None => DEFAULT_GATE.to_string(),
    };
    let limits = match parse_gate(&text_gate) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("nirudaw perf-gate: the gate file: {e}");
            return 2;
        }
    };
    let code = match run(&o, &limits) {
        Ok(r) => {
            print!("{}", text(&r));
            if let Some(p) = &o.json {
                match serde_json::to_string_pretty(&r) {
                    Ok(t) => {
                        if let Err(e) = std::fs::write(p, t + "\n") {
                            eprintln!("nirudaw perf-gate: {}: {e}", p.display());
                            return 1;
                        }
                    }
                    Err(e) => {
                        eprintln!("nirudaw perf-gate: {e}");
                        return 1;
                    }
                }
            }
            match r.verdict() {
                "PASS" => 0,
                "INVALID" => 3,
                _ => 1,
            }
        }
        Err(e) => {
            eprintln!("nirudaw perf-gate: {e}");
            1
        }
    };
    // 1.17: a run through the desktop's PipeWire must leave its graph
    // running (othala's was left stuck once): look, restore, say so.
    if o.jack {
        match crate::pwgraph::check_after_run("nirudaw perf-gate") {
            Ok(l) => eprintln!("{l}"),
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
    }
    code
}

fn child_load(args: &[String]) -> i32 {
    let mut o = LoadOpts {
        secs: 30.0,
        threads: std::thread::available_parallelism().map_or(2, |n| n.get()),
        seed: 1,
        io: None,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--secs" => o.secs = it.next().and_then(|v| v.parse().ok()).unwrap_or(o.secs),
            "--threads" => o.threads = it.next().and_then(|v| v.parse().ok()).unwrap_or(o.threads),
            "--seed" => o.seed = it.next().and_then(|v| v.parse().ok()).unwrap_or(1),
            "--io" => o.io = it.next().map(PathBuf::from),
            _ => return 2,
        }
    }
    let stop = Arc::new(AtomicBool::new(false));
    {
        // SIGTERM ends it between bursts.
        static STOP: AtomicBool = AtomicBool::new(false);
        extern "C" fn on_term(_: libc::c_int) {
            STOP.store(true, Ordering::SeqCst);
        }
        // SAFETY: the handler only stores to an atomic.
        unsafe { libc::signal(libc::SIGTERM, on_term as *const () as libc::sighandler_t) };
        let s = stop.clone();
        std::thread::spawn(move || loop {
            if STOP.load(Ordering::SeqCst) {
                s.store(true, Ordering::SeqCst);
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        });
    }
    desktop_load(&o, &stop);
    0
}

fn child_plain(args: &[String]) -> i32 {
    let mut o = PlainOpts {
        frames: 128,
        stages: 1,
        secs: 20.0,
        warm: 3.0,
        jack: false,
        prio: 83,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut num = || it.next().and_then(|v| v.parse::<f64>().ok());
        let ok = match a.as_str() {
            "--frames" => num().map(|v| o.frames = v as usize),
            "--stages" => num().map(|v| o.stages = v as usize),
            "--secs" => num().map(|v| o.secs = v),
            "--warm" => num().map(|v| o.warm = v),
            "--prio" => num().map(|v| o.prio = v as i32),
            "--jack" => {
                o.jack = true;
                Some(())
            }
            _ => None,
        };
        if ok.is_none() {
            return 2;
        }
    }
    match run_plain(&o) {
        Ok(r) => match serde_json::to_string(&r) {
            Ok(t) => {
                println!("{t}");
                0
            }
            Err(_) => 1,
        },
        Err(e) => {
            eprintln!("nirudaw perf-gate: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mode: &str, frames: usize, p99: f64, misses: u64) -> Run {
        Run {
            mode: mode.into(),
            frames,
            secs: 30.0,
            p99,
            misses,
            ..Run::default()
        }
    }

    #[test]
    fn the_built_in_gate_file_parses() {
        let l = parse_gate(DEFAULT_GATE).unwrap();
        assert!(l.iter().any(|l| l.key == "misses"));
        assert!(l.iter().any(|l| l.frames == "128"));
    }

    /// 1.17: the built-in limits pass the healthy hosts' runs (measured
    /// with the load) and catch the regressions they are there for.
    #[test]
    fn the_built_in_gate_passes_healthy_hosts_and_catches_the_regressions() {
        let l = parse_gate(DEFAULT_GATE).unwrap();
        let r = |mode: &str, frames, p99, p999, misses| {
            let mut x = run(mode, frames, p99, misses);
            x.secs = 20.0;
            x.p999 = p999;
            x
        };
        let healthy = [
            ("nosmt", r("engine", 128, 0.29, 0.35, 0)),
            ("nosmt", r("engine", 256, 0.25, 0.285, 0)),
            ("nosmt", r("plain", 128, 0.357, 0.36, 0)),
            ("smt", r("engine", 128, 0.405, 0.51, 0)),
            ("smt", r("engine", 256, 0.30, 0.40, 0)),
            ("smt", r("plain", 256, 0.36, 0.37, 0)),
        ];
        for (class, run) in &healthy {
            let f = judge_as(run, &l, class);
            assert!(f.is_empty(), "{class} {} {}: {f:?}", run.mode, run.frames);
        }
        let caught = [
            // 1.16.2 on studio: the probe slice.
            ("nosmt", r("engine", 128, 0.29, 1.135, 23)),
            // 0.15.93: the workers join late, one thread carries it.
            ("nosmt", r("engine", 128, 0.78, 0.80, 0)),
            ("smt", r("engine", 128, 0.62, 0.70, 0)),
            // studio's probe without the misses: the tail alone.
            ("nosmt", r("engine", 128, 0.22, 0.76, 0)),
            // A plain client that drops out under the shield.
            ("smt", r("plain", 128, 0.36, 0.37, 1)),
        ];
        for (class, run) in &caught {
            assert!(!judge_as(run, &l, class).is_empty(), "{class} {run:?}");
        }
    }

    #[test]
    fn bad_gate_lines_are_refused() {
        assert!(parse_gate("engine.128.p99\n").is_err());
        assert!(parse_gate("engine.128.p98 = 1\n").is_err());
        assert!(parse_gate("rig.128.p99 = 1\n").is_err());
        assert!(parse_gate("engine.x.p99 = 1\n").is_err());
        assert!(parse_gate("engine.128.p99 = lots\n").is_err());
        assert_eq!(parse_gate("# only a comment\n\n").unwrap(), vec![]);
    }

    #[test]
    fn the_most_specific_limit_wins_and_counts_are_per_minute() {
        let l =
            parse_gate("*.*.p99 = 0.5\nengine.*.p99 = 0.7\nengine.128.p99 = 0.9\n*.*.misses = 1\n")
                .unwrap();
        assert!(judge(&run("engine", 128, 0.85, 0), &l).is_empty());
        assert_eq!(judge(&run("engine", 256, 0.85, 0), &l).len(), 1);
        assert_eq!(judge(&run("plain", 128, 0.6, 0), &l).len(), 1);
        // 30 s: 1 miss is 2 a minute, over the limit of 1.
        let f = judge(&run("plain", 128, 0.1, 1), &l);
        assert_eq!(f.len(), 1);
        assert!(f[0].contains("misses 2.0/min"), "{f:?}");
    }

    #[test]
    fn a_host_class_limit_wins_over_every_hosts() {
        let l = parse_gate(
            "*.*.misses = 0\nnosmt:engine.128.misses = 3\nengine.128.p999 = 0.5\nsmt:engine.*.p999 = 0.4\n",
        )
        .unwrap();
        assert_eq!(l[1].class, "nosmt");
        assert_eq!(l[0].class, "*");
        // 30 s, 1 miss: 2 a minute.
        let r = run("engine", 128, 0.1, 1);
        assert!(judge_as(&r, &l, "nosmt").is_empty());
        assert_eq!(judge_as(&r, &l, "smt").len(), 1);
        let mut r = run("engine", 128, 0.1, 0);
        r.p999 = 0.45;
        assert!(judge_as(&r, &l, "nosmt").is_empty());
        assert_eq!(judge_as(&r, &l, "smt").len(), 1, "the class's own p999");
        // The plain client takes no class limit for the engine.
        assert_eq!(judge_as(&run("plain", 128, 0.1, 1), &l, "nosmt").len(), 1);
        assert!(parse_gate("vm:engine.128.p99 = 1\n").is_err());
        assert_eq!((host_class(6, 12), host_class(6, 6)), ("smt", "nosmt"));
    }

    #[test]
    fn a_run_without_real_time_is_invalid_not_a_pass() {
        assert!(invalid_reasons(None).is_empty());
        assert!(invalid_reasons(Some(95)).is_empty());
        assert_eq!(invalid_reasons(Some(0)).len(), 1);
        let mut r = Report {
            pass: true,
            rtprio_limit: Some(95),
            ..Report::default()
        };
        assert_eq!(r.verdict(), "PASS");
        assert!(text(&r).contains("perf gate: PASS"));
        assert!(text(&r).contains("real time: limit 95"));
        r.rtprio_limit = Some(0);
        r.invalid = invalid_reasons(Some(0));
        assert_eq!(r.verdict(), "INVALID");
        let t = text(&r);
        assert!(
            t.contains("perf gate: INVALID (the real-time priority limit is 0"),
            "{t}"
        );
        assert!(t.contains("WARNING: the real-time priority limit"), "{t}");
        r.pass = false;
        assert_eq!(r.verdict(), "INVALID", "INVALID wins over FAIL");
        r.invalid.clear();
        r.warnings.push("NIRUSCREENSAVER is running".into());
        assert_eq!(r.verdict(), "FAIL");
        assert!(text(&r).contains("WARNING: NIRUSCREENSAVER is running"));
    }

    #[test]
    fn rtbench_json_is_read() {
        let j = r#"{"frames":128,"driver":"JACK x","audio_prio":83,
            "playing":{"secs":20.0,"blocks":{"count":7500,"p50":0.2,"p99":0.4,"p999":0.6,"max":0.9,"over":0,"mean":0.2},
            "misses":2,"wake_us":[3.0,12.5,40.0]}}"#;
        let r = engine_run(j).unwrap();
        assert_eq!(
            (r.frames, r.blocks, r.misses, r.audio_prio),
            (128, 7500, 2, 83)
        );
        assert_eq!((r.p99, r.wake_p99_us), (0.4, 12.5));
        assert!(engine_run("not json").is_err());
    }

    #[test]
    fn the_plain_dsp_is_calibrated_and_the_built_in_driver_measures() {
        let stages = calibrate(128, 0.2);
        assert!(stages >= 1);
        let r = run_plain(&PlainOpts {
            frames: 128,
            stages,
            secs: 1.0,
            warm: 0.2,
            jack: false,
            prio: 0,
        })
        .unwrap();
        assert_eq!(r.mode, "plain");
        assert!(r.blocks > 200, "{r:?}");
        assert!(r.p50 > 0.0 && r.p50 <= r.p99 && r.p99 <= r.max, "{r:?}");
    }

    #[test]
    fn the_power_state_is_read() {
        let d = std::env::temp_dir().join(format!("perfgate-power-{}", std::process::id()));
        std::fs::create_dir_all(d.join("cpu0/cpufreq")).unwrap();
        assert_eq!(power_state(&d), "unknown");
        std::fs::write(d.join("cpu0/cpufreq/scaling_governor"), "powersave\n").unwrap();
        std::fs::write(
            d.join("cpu0/cpufreq/energy_performance_preference"),
            "balance_power\n",
        )
        .unwrap();
        assert_eq!(
            power_state(&d),
            "governor powersave, energy preference balance_power"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_desktop_load_stops_when_asked() {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let t = std::thread::spawn(move || {
            desktop_load(
                &LoadOpts {
                    secs: 30.0,
                    threads: 2,
                    seed: 3,
                    io: None,
                },
                &s,
            )
        });
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::SeqCst);
        let t0 = Instant::now();
        t.join().unwrap();
        assert!(t0.elapsed() < Duration::from_secs(2));
    }
}

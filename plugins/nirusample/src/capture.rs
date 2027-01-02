//! Recording what the desktop or one application plays, through PipeWire:
//! `pw-dump` lists the applications playing, `pw-record` captures the
//! default sink's monitor or one application's output stream as raw
//! stereo f32 on its stdout, which a reader thread collects.
//!
//! The capture stream is named `nirusample-capture` so it never shows up
//! in its own list.
use crate::json::{self, Value};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The error when pw-dump or pw-record is not installed.
pub const MISSING: &str = "PipeWire tools not found: install pipewire (pw-dump, pw-record)";
/// The same for a 34 character display.
pub const MISSING_SHORT: &str = "PipeWire tools missing: pw-record";
/// The node name of our own capture stream.
pub const NODE_NAME: &str = "nirusample-capture";
/// Labels are cut to this many characters.
pub const LABEL_CHARS: usize = 48;
/// Samples kept until drained (10 minutes of stereo at 48 kHz); more is dropped.
pub const MAX_BUFFER: usize = 48_000 * 2 * 600;

/// An error text short enough for a 34 character display.
pub fn short_error(e: &str) -> String {
    if e == MISSING {
        return MISSING_SHORT.to_string();
    }
    cut(e, 34)
}

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut out: String = s.chars().take(n.saturating_sub(3)).collect();
    out.push_str("...");
    out
}

/// An application stream that can be recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub serial: u32,
    /// node.name
    pub name: String,
    /// "Firefox: YouTube video": the application and what it plays, short.
    pub label: String,
    pub running: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    /// node.name of the default sink.
    pub default_sink: Option<String>,
    /// Applications playing (Stream/Output/Audio), running first.
    pub apps: Vec<Node>,
    // 1.19 own instrument
    /// Audio inputs (Audio/Source: microphones, interface inputs), by label.
    pub inputs: Vec<Node>,
}

fn prop_str<'a>(props: &'a Value, key: &str) -> Option<&'a str> {
    props
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn prop_u32(props: &Value, key: &str) -> Option<u32> {
    match props.get(key)? {
        Value::Num(n) if *n >= 0.0 && *n <= u32::MAX as f64 => Some(*n as u32),
        Value::Str(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// The sink name in a default metadata value: an object with "name" or a
/// string holding that object as JSON (or the plain name).
fn sink_name(v: &Value) -> Option<String> {
    match v {
        Value::Obj(_) => prop_str(v, "name").map(str::to_string),
        Value::Str(s) => match json::parse(s) {
            Ok(inner @ Value::Obj(_)) => prop_str(&inner, "name").map(str::to_string),
            _ => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        },
        _ => None,
    }
}

fn label(props: &Value) -> String {
    let app = prop_str(props, "application.name")
        .or_else(|| prop_str(props, "application.process.binary"))
        .or_else(|| prop_str(props, "node.description"))
        .or_else(|| prop_str(props, "node.name"))
        .unwrap_or("Application");
    let text = match prop_str(props, "media.name") {
        Some(m) if m != app => format!("{app}: {m}"),
        _ => app.to_string(),
    };
    cut(&text, LABEL_CHARS)
}

/// The applications and the default sink from `pw-dump` output.
pub fn parse_dump(text: &str) -> Result<Graph, String> {
    let v = json::parse(text).map_err(|e| format!("pw-dump: {e}"))?;
    let items = v.as_array().ok_or("pw-dump: not a list of objects")?;
    let mut g = Graph::default();
    let mut configured = None;
    for o in items {
        let kind = o.get("type").and_then(Value::as_str).unwrap_or("");
        let info = o.get("info");
        let props = o
            .get("props")
            .filter(|p| p.as_object().is_some())
            .or_else(|| info.and_then(|i| i.get("props")));
        let Some(props) = props else { continue };
        match kind {
            "PipeWire:Interface:Node" => {
                // 1.19 own instrument: the inputs (not monitors).
                if prop_str(props, "media.class") == Some("Audio/Source") {
                    let name = prop_str(props, "node.name").unwrap_or("").to_string();
                    let Some(serial) = prop_u32(props, "object.serial") else {
                        continue;
                    };
                    if name.is_empty() || name.starts_with("nirusample") {
                        continue;
                    }
                    let label = prop_str(props, "node.description")
                        .or_else(|| prop_str(props, "node.nick"))
                        .unwrap_or(&name)
                        .to_string();
                    let running = info.and_then(|i| i.get("state")).and_then(Value::as_str)
                        == Some("running");
                    g.inputs.push(Node {
                        serial,
                        name,
                        label: cut(&label, LABEL_CHARS),
                        running,
                    });
                    continue;
                }
                if prop_str(props, "media.class") != Some("Stream/Output/Audio") {
                    continue;
                }
                let name = prop_str(props, "node.name").unwrap_or("").to_string();
                let binary = prop_str(props, "application.process.binary").unwrap_or("");
                if name.starts_with("nirusample") || binary == "pw-record" {
                    continue;
                }
                let Some(serial) = prop_u32(props, "object.serial") else {
                    continue;
                };
                let running =
                    info.and_then(|i| i.get("state")).and_then(Value::as_str) == Some("running");
                g.apps.push(Node {
                    serial,
                    name,
                    label: label(props),
                    running,
                });
            }
            "PipeWire:Interface:Metadata" => {
                if prop_str(props, "metadata.name") != Some("default") {
                    continue;
                }
                let entries = o.get("metadata").and_then(Value::as_array).unwrap_or(&[]);
                for e in entries {
                    let key = e.get("key").and_then(Value::as_str);
                    let Some(name) = e.get("value").and_then(sink_name) else {
                        continue;
                    };
                    match key {
                        Some("default.audio.sink") => g.default_sink = Some(name),
                        Some("default.configured.audio.sink") => configured = Some(name),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if g.default_sink.is_none() {
        g.default_sink = configured;
    }
    // Running first, then by label (a stable sort keeps the dump's order).
    g.apps.sort_by(|a, b| {
        b.running
            .cmp(&a.running)
            .then_with(|| a.label.cmp(&b.label))
    });
    g.inputs.sort_by(|a, b| a.label.cmp(&b.label));
    Ok(g)
}

/// Spawn, retrying a moment when the program file is still busy (a script
/// just written, ETXTBSY).
fn spawn(cmd: &mut Command) -> std::io::Result<Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if e.raw_os_error() == Some(26) && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            r => return r,
        }
    }
}

fn spawn_error(program: &Path, e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        MISSING.to_string()
    } else {
        format!("could not start {}: {e}", program.display())
    }
}

/// Ask PipeWire for the applications playing (runs `pw-dump`, at most ~3 s).
pub fn query() -> Result<Graph, String> {
    query_with(Path::new("pw-dump"))
}

pub fn query_with(program: &Path) -> Result<Graph, String> {
    query_timeout(program, Duration::from_secs(3))
}

fn query_timeout(program: &Path, timeout: Duration) -> Result<Graph, String> {
    let mut child = spawn(
        Command::new(program)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()),
    )
    .map_err(|e| spawn_error(program, e))?;
    let mut out = child.stdout.take().ok_or("pw-dump: no output")?;
    let reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        b
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let bytes = reader.join().unwrap_or_default();
    match status {
        None => Err("pw-dump did not answer (is PipeWire running?)".into()),
        Some(s) if !s.success() => Err("pw-dump failed (is PipeWire running?)".into()),
        Some(_) => parse_dump(&String::from_utf8_lossy(&bytes)),
    }
}

/// What to record.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Everything the default output plays (its monitor).
    Desktop,
    /// One application's output stream.
    App { serial: u32, label: String },
    // 1.19 own instrument
    /// An audio input (a microphone, an interface's input), by node name.
    Source { name: String, label: String },
}

/// The pw-record arguments for `target`: raw stereo f32 at `rate` to stdout.
pub fn args(target: &Target, graph: &Graph, rate: u32) -> Vec<String> {
    let rate = rate.to_string();
    let mut a: Vec<String> = [
        "--rate",
        rate.as_str(),
        "--channels",
        "2",
        "--format",
        "f32",
        "--raw",
        "--media-category",
        "Capture",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut props = format!("{{ node.name={NODE_NAME} node.description=\"NIRUSAMPLE capture\"");
    match target {
        Target::Desktop => {
            props.push_str(" stream.capture.sink=true }");
            a.push("-P".into());
            a.push(props);
            if let Some(sink) = &graph.default_sink {
                a.push("--target".into());
                a.push(sink.clone());
            }
        }
        Target::App { serial, .. } => {
            props.push_str(" }");
            a.push("-P".into());
            a.push(props);
            a.push("--target".into());
            a.push(serial.to_string());
        }
        Target::Source { name, .. } => {
            props.push_str(" }");
            a.push("-P".into());
            a.push(props);
            a.push("--target".into());
            a.push(name.clone());
        }
    }
    a.push("-".into());
    a
}

/// What the reader threads share with the editor.
#[derive(Default)]
struct State {
    buf: Mutex<Vec<f32>>,
    /// f32 bits of the peak since the last `take_peak`.
    peak: AtomicU32,
    frames: AtomicU64,
    out_done: AtomicBool,
    err_done: AtomicBool,
    last_err: Mutex<String>,
}

/// A running pw-record.
pub struct Capture {
    child: Mutex<Child>,
    state: Arc<State>,
    threads: Vec<JoinHandle<()>>,
    stopped: bool,
}

/// Where the raw samples start: after a WAV header when the stream has one.
enum Head {
    NeedMore,
    Skip(usize),
}

fn wav_header(b: &[u8]) -> Head {
    if b.len() < 4 {
        return Head::NeedMore;
    }
    if &b[0..4] != b"RIFF" {
        return Head::Skip(0);
    }
    let mut p = 12;
    loop {
        if p + 8 > b.len() {
            return Head::NeedMore;
        }
        let size = u32::from_le_bytes([b[p + 4], b[p + 5], b[p + 6], b[p + 7]]) as usize;
        if &b[p..p + 4] == b"data" {
            return Head::Skip(p + 8);
        }
        p = p.saturating_add(8 + size + (size & 1));
        if p > 1 << 20 {
            // No data chunk in a sane header: take the rest as samples.
            return Head::Skip(b.len().min(p));
        }
    }
}

fn read_stdout(mut out: impl Read, st: Arc<State>) {
    let mut pending: Vec<u8> = Vec::new();
    let mut started = false;
    let mut chunk = vec![0u8; 1 << 16];
    loop {
        let n = match out.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        pending.extend_from_slice(&chunk[..n]);
        if !started {
            match wav_header(&pending) {
                Head::NeedMore => continue,
                Head::Skip(k) => {
                    pending.drain(..k.min(pending.len()));
                    started = true;
                }
            }
        }
        let whole = pending.len() / 8 * 8;
        if whole == 0 {
            continue;
        }
        let mut peak = 0f32;
        let mut samples = Vec::with_capacity(whole / 4);
        // An index loop: `as_chunks` is newer than the MSRV.
        for i in (0..whole).step_by(4) {
            let b = &pending[i..i + 4];
            let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let v = if v.is_finite() { v } else { 0.0 };
            peak = peak.max(v.abs());
            samples.push(v);
        }
        pending.drain(..whole);
        st.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        st.frames.fetch_add((whole / 8) as u64, Ordering::Relaxed);
        if let Ok(mut buf) = st.buf.lock() {
            let room = MAX_BUFFER.saturating_sub(buf.len()) / 2 * 2;
            buf.extend_from_slice(&samples[..samples.len().min(room)]);
        }
    }
    st.out_done.store(true, Ordering::Release);
}

fn read_stderr(err: impl Read, st: Arc<State>) {
    for line in BufReader::new(err).lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if !line.is_empty() {
            if let Ok(mut l) = st.last_err.lock() {
                *l = line.chars().take(200).collect();
            }
        }
    }
    st.err_done.store(true, Ordering::Release);
}

impl Capture {
    /// Start `pw-record` (from PATH) for `target`.
    pub fn start(target: &Target, graph: &Graph, rate: u32) -> Result<Capture, String> {
        Capture::start_with(Path::new("pw-record"), args(target, graph, rate))
    }

    pub fn start_with(program: &Path, args: Vec<String>) -> Result<Capture, String> {
        let mut child = spawn(
            Command::new(program)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
        )
        .map_err(|e| spawn_error(program, e))?;
        let state = Arc::new(State::default());
        let mut threads = Vec::new();
        if let Some(out) = child.stdout.take() {
            let st = state.clone();
            threads.push(std::thread::spawn(move || read_stdout(out, st)));
        } else {
            state.out_done.store(true, Ordering::Release);
        }
        if let Some(err) = child.stderr.take() {
            let st = state.clone();
            threads.push(std::thread::spawn(move || read_stderr(err, st)));
        } else {
            state.err_done.store(true, Ordering::Release);
        }
        Ok(Capture {
            child: Mutex::new(child),
            state,
            threads,
            stopped: false,
        })
    }

    /// Move the interleaved stereo samples read since the last call into
    /// `out` (appended).
    pub fn drain(&self, out: &mut Vec<f32>) {
        if let Ok(mut buf) = self.state.buf.lock() {
            out.append(&mut buf);
        }
    }

    /// The peak level since the last call, linear.
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.state.peak.swap(0, Ordering::Relaxed))
    }

    /// Frames read so far.
    pub fn frames(&self) -> u64 {
        self.state.frames.load(Ordering::Relaxed)
    }

    /// Some(text) when pw-record has ended on its own (its stderr's last
    /// line when it wrote one).
    pub fn error(&self) -> Option<String> {
        if !self.state.out_done.load(Ordering::Acquire)
            || !self.state.err_done.load(Ordering::Acquire)
        {
            return None;
        }
        let status = self.child.lock().ok()?.try_wait().ok()??;
        let last = self
            .state
            .last_err
            .lock()
            .map(|l| l.clone())
            .unwrap_or_default();
        Some(match (last.is_empty(), status.success()) {
            (false, _) => format!("pw-record: {last}"),
            (true, true) => "pw-record stopped (the source is gone?)".to_string(),
            (true, false) => format!("pw-record failed ({status})"),
        })
    }

    /// Stop: end pw-record and its reader threads.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
        // The pipes close with the process; a grandchild still holding them
        // would block a join, so a thread not done in time is left alone.
        let deadline = Instant::now() + Duration::from_millis(500);
        for t in self.threads.drain(..) {
            while !t.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nirusample-test-{}-capture-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A made-up pw-dump: a sink, two players (one running), a recorder,
    /// our own capture, a MIDI bridge and the default metadata.
    const DUMP: &str = r#"[
  { "id": 0, "type": "PipeWire:Interface:Core", "version": 4,
    "info": { "name": "pipewire-0", "props": { "core.name": "pipewire-0" } } },
  { "id": 40, "type": "PipeWire:Interface:Node", "version": 3,
    "info": { "state": "running",
      "props": { "object.serial": 40, "node.name": "alsa_output.pci-0000_00_1f.3.analog-stereo",
        "node.description": "Built-in Audio Analog Stereo", "media.class": "Audio/Sink" } } },
  { "id": 51, "type": "PipeWire:Interface:Node", "version": 3,
    "info": { "state": "idle",
      "props": { "object.serial": 512, "node.name": "Example Player",
        "application.name": "Example Player", "application.process.binary": "explayer",
        "media.name": "Example Player", "media.class": "Stream/Output/Audio" } } },
  { "id": 52, "type": "PipeWire:Interface:Node", "version": 3,
    "info": { "state": "running",
      "props": { "object.serial": "777", "node.name": "Browser",
        "application.process.binary": "browser",
        "media.name": "A very long video title that goes on and on åäö forever",
        "media.class": "Stream/Output/Audio" } } },
  { "id": 53, "type": "PipeWire:Interface:Node", "version": 3,
    "info": { "state": "suspended",
      "props": { "object.serial": 900, "node.name": "drums",
        "node.description": "Drum machine", "media.class": "Stream/Output/Audio" } } },
  { "id": 60, "type": "PipeWire:Interface:Node", "version": 3,
    "info": { "state": "running",
      "props": { "object.serial": 600, "node.name": "pw-record",
        "application.name": "pw-record", "application.process.binary": "pw-record",
        "media.class": "Stream/Input/Audio" } } },
  { "id": 61, "type": "PipeWire:Interface:Node", "version": 3,
    "info": { "state": "running",
      "props": { "object.serial": 601, "node.name": "nirusample-capture",
        "media.class": "Stream/Output/Audio" } } },
  { "id": 70, "type": "PipeWire:Interface:Node", "version": 3,
    "info": { "state": "suspended",
      "props": { "object.serial": 70, "node.name": "Midi-Bridge", "media.class": "Midi/Bridge" } } },
  { "id": 80, "type": "PipeWire:Interface:Metadata", "version": 3,
    "props": { "metadata.name": "default" },
    "metadata": [
      { "subject": 0, "key": "default.configured.audio.sink", "type": "Spa:String:JSON",
        "value": "{\"name\":\"alsa_output.usb-other\"}" },
      { "subject": 0, "key": "default.audio.sink", "type": "Spa:String:JSON",
        "value": { "name": "alsa_output.pci-0000_00_1f.3.analog-stereo" } },
      { "subject": 0, "key": "default.audio.source", "type": "Spa:String:JSON",
        "value": { "name": "alsa_input.pci-0000_00_1f.3.analog-stereo" } }
    ] },
  { "id": 81, "type": "PipeWire:Interface:Metadata", "version": 3,
    "props": { "metadata.name": "route-settings" }, "metadata": [] }
]"#;

    #[test]
    fn parses_a_dump() {
        let g = parse_dump(DUMP).unwrap();
        assert_eq!(
            g.default_sink.as_deref(),
            Some("alsa_output.pci-0000_00_1f.3.analog-stereo")
        );
        let serials: Vec<u32> = g.apps.iter().map(|n| n.serial).collect();
        assert_eq!(serials, [777, 900, 512]);
        assert!(g.apps[0].running && !g.apps[1].running);
        assert_eq!(g.apps[0].name, "Browser");
        assert!(g.apps[0].label.starts_with("browser: A very long"));
        assert!(g.apps[0].label.ends_with("..."));
        assert_eq!(g.apps[0].label.chars().count(), LABEL_CHARS);
        assert_eq!(g.apps[1].label, "Drum machine");
        assert_eq!(g.apps[2].label, "Example Player");
        // The string form of the value, and the configured sink as fallback.
        let alt = DUMP.replace(
            r#""value": { "name": "alsa_output.pci-0000_00_1f.3.analog-stereo" }"#,
            r#""value": "{ \"name\": \"alsa_output.string-form\" }""#,
        );
        assert_eq!(
            parse_dump(&alt).unwrap().default_sink.as_deref(),
            Some("alsa_output.string-form")
        );
        let alt = DUMP.replace("\"default.audio.sink\"", "\"other.key\"");
        assert_eq!(
            parse_dump(&alt).unwrap().default_sink.as_deref(),
            Some("alsa_output.usb-other")
        );
        assert!(parse_dump("{}").is_err());
        assert!(parse_dump("[ {").is_err());
        assert_eq!(parse_dump("[]").unwrap(), Graph::default());
        assert_eq!(
            parse_dump("[1, null, {\"type\": 3}]").unwrap(),
            Graph::default()
        );
    }

    #[test]
    fn builds_arguments() {
        let g = parse_dump(DUMP).unwrap();
        let a = args(&Target::Desktop, &g, 48000);
        assert_eq!(
            a,
            [
                "--rate",
                "48000",
                "--channels",
                "2",
                "--format",
                "f32",
                "--raw",
                "--media-category",
                "Capture",
                "-P",
                "{ node.name=nirusample-capture node.description=\"NIRUSAMPLE capture\" stream.capture.sink=true }",
                "--target",
                "alsa_output.pci-0000_00_1f.3.analog-stereo",
                "-",
            ]
        );
        let a = args(&Target::Desktop, &Graph::default(), 44100);
        assert!(!a.contains(&"--target".to_string()));
        let app = Target::App {
            serial: 777,
            label: "browser".into(),
        };
        let a = args(&app, &g, 96000);
        assert_eq!(a[1], "96000");
        assert!(!a.iter().any(|s| s.contains("capture.sink")));
        assert_eq!(a[a.len() - 3..], ["--target", "777", "-"]);
    }

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        p
    }

    fn wait_for(mut f: impl FnMut() -> bool) {
        let t = Instant::now();
        while !f() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn raw(samples: &[f32]) -> Vec<u8> {
        samples.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn records_from_a_fake_pw_record() {
        let dir = tmp("record");
        let samples: Vec<f32> = (0..20_000)
            .map(|i| ((i as f32) * 0.01).sin() * 0.5)
            .collect();
        let mut bytes = raw(&samples);
        bytes.extend_from_slice(&[1, 2, 3]); // a partial frame at the end
        let data = dir.join("frames.raw");
        fs::write(&data, &bytes).unwrap();
        let prog = script(
            &dir,
            "pw-record",
            &format!("cat '{}'\nexec sleep 5", data.display()),
        );
        let c = Capture::start_with(&prog, vec!["--raw".into(), "-".into()]).unwrap();
        wait_for(|| c.frames() >= 10_000);
        assert_eq!(c.frames(), 10_000);
        let mut got = Vec::new();
        c.drain(&mut got);
        assert_eq!(got, samples);
        let peak = c.take_peak();
        assert!((peak - 0.5).abs() < 1e-3, "{peak}");
        assert_eq!(c.take_peak(), 0.0);
        c.drain(&mut got);
        assert_eq!(got.len(), 20_000);
        assert_eq!(c.error(), None); // still running
        let t = Instant::now();
        c.stop();
        assert!(t.elapsed() < Duration::from_secs(2));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn skips_a_wav_header() {
        let dir = tmp("header");
        let samples: Vec<f32> = vec![0.25, -0.25, 0.75, -0.125];
        let mut bytes = b"RIFF\xff\xff\xff\xffWAVEfmt \x10\0\0\0".to_vec();
        bytes.extend_from_slice(&[3, 0, 2, 0, 0x80, 0xbb, 0, 0, 0, 0, 0, 0, 8, 0, 32, 0]);
        bytes.extend_from_slice(b"PEAK\x04\0\0\0abcd");
        bytes.extend_from_slice(b"data\xff\xff\xff\xff");
        bytes.extend_from_slice(&raw(&samples));
        let data = dir.join("frames.wav");
        fs::write(&data, &bytes).unwrap();
        let prog = script(&dir, "pw-record", &format!("cat '{}'", data.display()));
        let c = Capture::start_with(&prog, Vec::new()).unwrap();
        wait_for(|| c.error().is_some());
        let mut got = Vec::new();
        c.drain(&mut got);
        assert_eq!(got, samples);
        assert_eq!(c.frames(), 2);
        assert!(c.error().unwrap().contains("stopped"));
        drop(c);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reports_errors() {
        let dir = tmp("errors");
        let prog = script(
            &dir,
            "pw-record",
            "echo 'starting' >&2\necho 'stream error: target not found' >&2\nexit 1",
        );
        let c = Capture::start_with(&prog, Vec::new()).unwrap();
        wait_for(|| c.error().is_some());
        assert_eq!(
            c.error().as_deref(),
            Some("pw-record: stream error: target not found")
        );
        c.stop();
        let missing = dir.join("no-such-pw-record");
        let e = Capture::start_with(&missing, Vec::new()).err().unwrap();
        assert_eq!(e, MISSING);
        assert_eq!(short_error(&e), MISSING_SHORT);
        assert!(MISSING_SHORT.chars().count() <= 34);
        assert!(short_error(&"x".repeat(80)).chars().count() <= 34);
        assert_eq!(query_with(&missing).err().unwrap(), MISSING);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn queries_a_fake_pw_dump() {
        let dir = tmp("dump");
        let json = dir.join("dump.json");
        fs::write(&json, DUMP).unwrap();
        let prog = script(&dir, "pw-dump", &format!("cat '{}'", json.display()));
        let g = query_with(&prog).unwrap();
        assert_eq!(g, parse_dump(DUMP).unwrap());
        let fail = script(&dir, "pw-dump-fail", "echo 'no pipewire' >&2\nexit 1");
        assert!(query_with(&fail).unwrap_err().contains("PipeWire"));
        let hang = script(&dir, "pw-dump-hang", "exec sleep 10");
        let t = Instant::now();
        assert!(query_timeout(&hang, Duration::from_millis(200)).is_err());
        assert!(t.elapsed() < Duration::from_secs(2));
        fs::remove_dir_all(&dir).unwrap();
    }
}

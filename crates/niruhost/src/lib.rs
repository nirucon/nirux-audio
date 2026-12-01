//! NIRUHOST: hosting third-party (and NIRUX) CLAP and VST3 plugins for the
//! NIRUMASTERLAB app's insert slots, **out of process**.
//!
//! # Design
//!
//! Every plugin instance runs in its own helper process,
//! `nirumasterlab-host` (the binary of this crate, installed next to the
//! app). A plugin that crashes, hangs or leaks takes only its helper down;
//! the app notices (the audio call returns [`Processed::Dead`], control
//! calls return `Err`) and can respawn it on a non-realtime thread.
//!
//! ```text
//!   app (NIRUMASTERLAB)                         helper (one per plugin)
//!   ┌───────────────────────┐  Unix socket pair  ┌──────────────────────────┐
//!   │ Remote (control)      │◀──── framed ──────▶│ main thread: control,     │
//!   │  load/state/editor    │     messages       │ plugin main-thread calls, │
//!   │                       │                    │ X11 editor window, run    │
//!   │ AudioPort (realtime)  │  memfd, mapped in  │ loop (fds and timers)     │
//!   │  write in, bump req,  │◀── both: header ──▶│ audio thread: futex wait  │
//!   │  futex wake, bounded  │   + 4 x max_block  │ on req, process, set      │
//!   │  futex wait on reply  │     f32 buffers    │ reply, futex wake         │
//!   └───────────────────────┘                    └──────────────────────────┘
//! ```
//!
//! * **Control** ([`proto`]): a Unix socket pair; the helper inherits its
//!   end as a file descriptor. Small length-prefixed messages: load
//!   (format, path, plugin id, rate, max block), get and set state, show and
//!   hide the editor, bypass, ping, shutdown. Every request has one reply
//!   and a timeout; a helper that does not answer in time is killed.
//! * **Audio** ([`shm`]): one memfd shared by both processes: a header with
//!   a request and a reply counter (on separate cache lines), latency, tail,
//!   bypass and editor flags, then stereo f32 input and output buffers of
//!   `max_block` frames. [`AudioPort::process`] copies the input in, bumps
//!   the request counter, wakes the helper with a shared futex and waits for
//!   the reply with a futex wait bounded by a deadline (by default half the
//!   block's duration). It never allocates, locks or does I/O apart from the
//!   futex calls, `clock_gettime` (vDSO) and, only when the helper is late, a
//!   zero-timeout `poll` that tells a dead helper from a slow one. A late
//!   block returns [`Processed::Late`] with the buffers untouched (the caller
//!   plays the input dry); the next call first waits (within its own
//!   deadline) for the late block to finish, so the two sides never touch a
//!   buffer at the same time.
//! * **Threads**: [`Remote`] (the control handle) and [`AudioPort`] (the
//!   only thing the audio thread touches) are both `Send`. Create the
//!   `Remote` on a worker thread, [`Remote::take_port`] and move the port to
//!   the audio thread; hand it back (or drop it) on a non-realtime thread:
//!   dropping the last handle unmaps memory.
//! * **Latency** is reported by the plugin (CLAP `latency`, VST3
//!   `getLatencySamples`) and kept current in the shared header (a plugin
//!   may change it: the helper restarts it and stores the new value), so
//!   [`Remote::latency`] and [`AudioPort::latency`] never block. Offline
//!   renders compensate it with [`render_offline`] or
//!   [`Remote::flush_latency`]. Bypass is delay compensated (the helper keeps
//!   processing, so nothing jumps when it is switched back on).
//! * **Editors**: the helper opens its own top-level X11 window titled with
//!   the plugin's name and embeds the plugin's GUI (CLAP `gui` with
//!   `CLAP_WINDOW_API_X11`; VST3 `IPlugView` with
//!   `kPlatformTypeX11EmbedWindowID`), follows resize requests and closes on
//!   the window manager's close button. The helper's main loop is the run
//!   loop VST3 GUIs need on Linux (`IRunLoop` fd handlers and timers) and
//!   serves CLAP `timer-support` and `posix-fd-support` the same way.
//! * **Scanning** ([`scan`]): each file is loaded in a helper with a timeout;
//!   results are cached by path, size and mtime; a file that crashes or
//!   hangs the scan is blocklisted in the cache and only retried when it
//!   changes or with `force`.
//!
//! Why not in process: a mastering app holds hours of work; one bad plugin
//! must not end the session, and plugin GUIs need their own X11 event and
//! run loop, which is far simpler to give each plugin in its own process.
//! The cost is one round trip per block and one process per instance.
//! Measured (release build, NIRUEQ, 256-frame blocks at 48 kHz, the
//! `realtime_thread_never_allocates` test): about 5 us of the calling
//! thread's CPU time per block, and a wall round trip of 40 to 50 us of
//! which the plugin's own processing is about 22 us, so the hand-over adds
//! roughly 20 to 25 us (two futex wake-ups and context switches). That is
//! under 1 % of a 5.3 ms block.
//!
//! # Example: offline render through a chain with latency compensation
//!
//! ```no_run
//! # fn main() -> Result<(), String> {
//! let found = niruhost::scan(&niruhost::default_cache_path(), false, &|_, _, _| {});
//! let mut chain: Vec<niruhost::Remote> = found.plugins.iter().take(2)
//!     .map(|d| niruhost::Remote::spawn(d, 48000.0, 1024))
//!     .collect::<Result<_, _>>()?;
//! let (l, r) = (vec![0.0f32; 48000], vec![0.0f32; 48000]);
//! // Output has the input's length and is aligned with it.
//! let (out_l, out_r) = niruhost::render_offline(&mut chain, &l, &r, 1024)?;
//! # let _ = (out_l, out_r); Ok(()) }
//! ```
//!
//! # Example: an insert chain on the realtime thread
//!
//! ```no_run
//! # fn main() -> Result<(), String> {
//! # let desc: niruhost::PluginDesc = unimplemented!();
//! // Worker thread: spawn, restore state, take the realtime half.
//! let mut remote = niruhost::Remote::spawn(&desc, 48000.0, 4096)?;
//! let mut port = remote.take_port().unwrap();
//! // Audio thread (no allocation, no locks):
//! let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
//! match port.process(&mut l, &mut r) {
//!     niruhost::Processed::Ok => {}     // l, r hold the plugin's output
//!     niruhost::Processed::Late => {}   // l, r untouched: play dry
//!     niruhost::Processed::Dead => {}   // untouched; respawn on the worker
//! }
//! # Ok(()) }
//! ```
pub mod b64;
pub mod proto;
mod remote;
pub mod scan;
pub mod shm;

#[doc(hidden)]
pub mod host;

pub use remote::{render_offline, AudioPort, Processed, Remote};
pub use scan::{default_cache_path, scan, scan_paths};

use std::path::{Path, PathBuf};

/// The helper binary's name.
pub const HELPER_NAME: &str = "nirumasterlab-host";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Clap,
    Vst3,
}

impl Format {
    pub fn as_str(self) -> &'static str {
        match self {
            Format::Clap => "clap",
            Format::Vst3 => "vst3",
        }
    }
    pub fn parse(s: &str) -> Option<Format> {
        match s {
            "clap" | "CLAP" => Some(Format::Clap),
            "vst3" | "VST3" => Some(Format::Vst3),
            _ => None,
        }
    }
}

/// One plugin in a file: what the app lists and what [`Remote::spawn`]
/// loads. `id` is the CLAP plugin id or the VST3 class id (32 hex digits).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginDesc {
    pub format: Format,
    pub path: PathBuf,
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    pub has_gui: bool,
}

/// What a scan found: effects that can be inserted, and the files that
/// could not be loaded (path, reason).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanResult {
    pub plugins: Vec<PluginDesc>,
    pub blocked: Vec<(PathBuf, String)>,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// Where plugins are looked for: `$CLAP_PATH` (colon separated), `~/.clap`,
/// `/usr/lib/clap`, `/usr/local/lib/clap`, then `$VST3_PATH`, `~/.vst3`,
/// `/usr/lib/vst3`, `/usr/local/lib/vst3`. Duplicates are dropped.
pub fn search_paths() -> Vec<PathBuf> {
    paths_for(
        home().as_deref(),
        std::env::var_os("CLAP_PATH"),
        std::env::var_os("VST3_PATH"),
    )
}

fn paths_for(
    home: Option<&Path>,
    clap_env: Option<std::ffi::OsString>,
    vst3_env: Option<std::ffi::OsString>,
) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if !p.as_os_str().is_empty() && !out.contains(&p) {
            out.push(p);
        }
    };
    for p in clap_env.iter().flat_map(std::env::split_paths) {
        add(p);
    }
    if let Some(h) = home {
        add(h.join(".clap"));
    }
    add(PathBuf::from("/usr/lib/clap"));
    add(PathBuf::from("/usr/local/lib/clap"));
    for p in vst3_env.iter().flat_map(std::env::split_paths) {
        add(p);
    }
    if let Some(h) = home {
        add(h.join(".vst3"));
    }
    add(PathBuf::from("/usr/lib/vst3"));
    add(PathBuf::from("/usr/local/lib/vst3"));
    out
}

fn is_file(p: &Path) -> bool {
    std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false)
}

/// The helper binary: `$NIRUHOST_HELPER`, then next to the running
/// executable, then on `$PATH`, then in a directory above the executable
/// (the cargo target directory, for tests). Falls back to the bare name.
pub fn helper_path() -> PathBuf {
    if let Some(p) = std::env::var_os("NIRUHOST_HELPER").map(PathBuf::from) {
        if is_file(&p) {
            return p;
        }
    }
    let exe = std::env::current_exe().ok();
    if let Some(dir) = exe.as_ref().and_then(|e| e.parent()) {
        let p = dir.join(HELPER_NAME);
        if is_file(&p) {
            return p;
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join(HELPER_NAME);
            if is_file(&p) {
                return p;
            }
        }
    }
    // Tests: the test binary sits somewhere below the profile directory.
    if let Some(exe) = exe.as_ref() {
        for dir in exe.ancestors().skip(2).take(5) {
            let p = dir.join(HELPER_NAME);
            if is_file(&p) {
                return p;
            }
        }
    }
    PathBuf::from(HELPER_NAME)
}

/// A plugin state as text for the project file (base64, one line).
pub fn state_to_text(bytes: &[u8]) -> String {
    b64::encode(bytes)
}

/// The bytes of [`state_to_text`]; `None` when the text is not base64.
pub fn state_from_text(s: &str) -> Option<Vec<u8>> {
    b64::decode(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_text_round_trip() {
        for n in 0..300usize {
            let b: Vec<u8> = (0..n).map(|i| (i * 37 + n) as u8).collect();
            let t = state_to_text(&b);
            assert!(t.is_ascii() && !t.contains('\n') && !t.contains('"'));
            assert_eq!(state_from_text(&t).unwrap(), b);
        }
        assert_eq!(state_to_text(b"NIRUX"), "TklSVVg=");
        assert!(state_from_text("not base64!").is_none());
        assert!(state_from_text("TklSVVg").is_none(), "missing padding");
        // Line breaks and spaces from an edited project file are allowed.
        assert_eq!(state_from_text(" TklS\nVVg= ").unwrap(), b"NIRUX");
    }

    #[test]
    fn search_paths_follow_the_conventions() {
        let p = paths_for(
            Some(Path::new("/home/u")),
            Some("/opt/a/clap::/home/u/.clap".into()),
            Some("/opt/v".into()),
        );
        let want: Vec<PathBuf> = [
            "/opt/a/clap",
            "/home/u/.clap",
            "/usr/lib/clap",
            "/usr/local/lib/clap",
            "/opt/v",
            "/home/u/.vst3",
            "/usr/lib/vst3",
            "/usr/local/lib/vst3",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(p, want, "env first, no empty entries, no duplicates");
        let bare = paths_for(None, None, None);
        assert_eq!(bare.len(), 4);
        assert!(search_paths().contains(&PathBuf::from("/usr/lib/vst3")));
    }

    #[test]
    fn format_names() {
        for f in [Format::Clap, Format::Vst3] {
            assert_eq!(Format::parse(f.as_str()), Some(f));
        }
        assert_eq!(Format::parse("lv2"), None);
    }
}

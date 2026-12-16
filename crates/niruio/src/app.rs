//! Helpers for a standalone app (NIRUDAMB, NIRU 4T DARKNESS): one running
//! app per user, the short device list and the messages when there is no
//! window.
use std::io::{Read, Seek, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

/// Exit codes: another copy of the app already runs (its window was asked to come
/// up), and no window could be opened (run with --no-gui to play without).
pub const EXIT_RUNNING: i32 = 3;
pub const EXIT_NO_WINDOW: i32 = 4;

/// The lock file (`app` is the program's name, `nirudamb`) that keeps one
/// app running per user: in
/// `$XDG_RUNTIME_DIR`, else in /tmp with the user id in its name.
pub fn lock_path_for(app: &str) -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
    {
        Some(d) => d.join(format!("{app}.lock")),
        // SAFETY: getuid cannot fail.
        None => std::env::temp_dir().join(format!("{app}-{}.lock", unsafe { libc::getuid() })),
    }
}

/// The outcome of `claim`.
#[derive(Debug)]
pub enum Instance {
    /// This is the only one: keep the file open while the app runs (the
    /// lock goes with the process, also when it crashes).
    First(std::fs::File),
    /// Another app holds the lock: its process id when it wrote one.
    Running(Option<i32>),
}

/// Take the app's lock at `path` (an flock, so a stale file from a crash
/// does not count) and write our process id into it.
pub fn claim(path: &Path) -> std::io::Result<Instance> {
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    // SAFETY: a valid open file descriptor.
    let r = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if r != 0 {
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::EWOULDBLOCK) {
            let mut text = String::new();
            let _ = f.read_to_string(&mut text);
            return Ok(Instance::Running(text.trim().parse().ok()));
        }
        return Err(e);
    }
    f.set_len(0)?;
    f.rewind()?;
    write!(f, "{}", std::process::id())?;
    f.flush()?;
    Ok(Instance::First(f))
}

/// A device the SETUP page lists only with ADVANCED on: raw `hw:` devices
/// and HDMI or DisplayPort outputs (a monitor's speakers, rarely what a
/// player wants). Default, the JACK (PipeWire) devices and ALSA's
/// default and plug devices stay in the short list.
pub fn advanced_device(id: &str, name: &str) -> bool {
    let id_l = id.to_ascii_lowercase();
    let both = format!("{id_l} {}", name.to_ascii_lowercase());
    id_l.starts_with("hw:")
        || both.contains("hdmi")
        || both.contains("displayport")
        || both.contains("display port")
}

/// The message for a window that could not be opened.
pub fn no_window_text_for(app: &str, err: &str) -> String {
    format!(
        "{app} cannot open its window ({err}). Check DISPLAY, or start it with --no-gui to play without a window."
    )
}

/// A desktop notification through notify-send, when there is one (an app
/// started from a launcher has no terminal to print to).
pub fn notify_as(app: &str, summary: &str, body: &str) {
    let _ = std::process::Command::new("notify-send")
        .arg(format!("--app-name={app}"))
        .args(["--urgency=critical", summary, body])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|mut c| {
            // Reap it on a thread so it never lingers as a zombie.
            std::thread::spawn(move || {
                let _ = c.wait();
            })
        });
}

//! The standalone app without a window: it starts on the null output,
//! records the master to a 32-bit float WAV, saves its session and stops
//! cleanly on SIGTERM; a second one says the first runs (exit 3); the
//! list commands and --help run. Everything stays in a private folder
//! (HOME, XDG_CONFIG_HOME, XDG_RUNTIME_DIR) and no MIDI client is made.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_niru4tdarkness");

fn private_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("niru4t-app-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for sub in ["home", "config", "run"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(d.join("run"), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    d
}

fn app(d: &Path) -> Command {
    let mut c = Command::new(BIN);
    c.env("HOME", d.join("home"))
        .env("XDG_CONFIG_HOME", d.join("config"))
        .env("XDG_RUNTIME_DIR", d.join("run"))
        .env("XDG_DATA_HOME", d.join("home"))
        .env("NIRU4T_NO_MIDI", "1")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        // No desktop notification reaches a real session.
        .env_remove("DBUS_SESSION_BUS_ADDRESS");
    c
}

#[test]
fn plays_headless_records_and_keeps_the_session() {
    let d = private_dir("smoke");
    let wav = d.join("take.wav");
    let mut child = app(&d)
        .args([
            "--no-gui",
            "--backend",
            "null",
            "--midi",
            "none",
            "--record",
        ])
        .arg(&wav)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    // A second one: the first runs.
    let second = app(&d)
        .args(["--no-gui", "--backend", "null"])
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(3), "{second:?}");
    // SAFETY: a process this test started.
    unsafe {
        libc::kill(child.id() as i32, libc::SIGTERM);
    }
    let t = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "did not stop");
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut err = String::new();
    use std::io::Read;
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert!(status.success(), "{status:?}: {err}");
    let bytes = std::fs::read(&wav).unwrap();
    assert_eq!(&bytes[20..22], &3u16.to_le_bytes(), "IEEE float: {err}");
    let w = niruaudio::wav::parse(&bytes).unwrap();
    assert_eq!(w.channels.len(), 2);
    assert!(
        w.channels[0].len() > 24_000,
        "{} frames",
        w.channels[0].len()
    );
    assert!(w.channels.iter().flatten().all(|x| x.is_finite()));
    let session = d.join("config/nirux-audio/niru4tdarkness/session.txt");
    let text = std::fs::read_to_string(&session).unwrap();
    assert!(text.contains("io.github.nirucon.niru4tdarkness"));
    assert!(text.contains("preset = \"Init\""), "{text}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn no_display_says_so() {
    let d = private_dir("nodisplay");
    let out = app(&d).args(["--backend", "null"]).output().unwrap();
    assert_eq!(out.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&out.stderr).contains("DISPLAY"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn commands_run() {
    let d = private_dir("cmds");
    let v = app(&d).arg("--version").output().unwrap();
    assert!(v.status.success());
    assert!(String::from_utf8_lossy(&v.stdout).starts_with("niru4tdarkness "));
    let h = app(&d).arg("--help").output().unwrap();
    assert!(h.status.success());
    assert!(String::from_utf8_lossy(&h.stdout).contains("--list-midi"));
    let l = app(&d)
        .args(["--list-devices", "--backend", "null"])
        .output()
        .unwrap();
    assert!(l.status.success());
    assert_eq!(
        app(&d).arg("--nonsense").output().unwrap().status.code(),
        Some(2)
    );
    let _ = std::fs::remove_dir_all(&d);
}

//! The standalone app in a private folder: --version and --help run,
//! --no-gui plays on the null backend (duplex, the input on), saves its
//! session and stops cleanly on SIGTERM; --input-mode is checked.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_nirurig");

fn private_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nirurig-app-{tag}-{}", std::process::id()));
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
        .env("NIRURIG_NO_MIDI", "1")
        .env("NIRUAPP_SYNC", "off")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS");
    c
}

#[test]
fn version_and_help() {
    let d = private_dir("help");
    let out = app(&d).arg("--version").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("nirurig "));
    let out = app(&d).arg("--help").output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("--input-mode"));
    let out = app(&d).args(["--input-mode", "sideways"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn plays_without_a_window_and_saves_the_session() {
    let d = private_dir("play");
    let mut child = app(&d)
        .args(["--no-gui", "--backend", "null", "--input-mode", "mono"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        child.try_wait().unwrap().is_none(),
        "the app stopped by itself"
    );
    // SAFETY: a signal to the child this test started.
    unsafe {
        libc_kill(child.id() as i32, 15);
    }
    let t = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "no stop on SIGTERM");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success() || status.code() == Some(0), "{status:?}");
    let session = d.join("config/nirux-audio/nirurig/session.txt");
    let text = std::fs::read_to_string(&session).unwrap();
    assert!(text.contains("Init"), "{text}");
    let _ = std::fs::remove_dir_all(&d);
}

extern "C" {
    #[link_name = "kill"]
    fn libc_kill(pid: i32, sig: i32) -> i32;
}

//! NIRUVAULT, the suite's sync of DAW projects between computers: when a
//! project is opened, the vault fetches a newer version first (if nothing
//! here is unsent) and says who else has it open; a save is sent after a
//! short quiet time; closing clears the "open here" mark.
//!
//! Everything goes through the `niruvault` command (`open`, `saved`,
//! `close`) on worker threads or as detached processes, never on the audio
//! thread. Without `niruvault` on the PATH (or with
//! `NIRUDAW_NIRUVAULT=none`) every call is a no-op.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// How long `open` may wait for the vault (it fetches before the load).
pub const OPEN_WAIT_SECS: u64 = 30;

/// The `niruvault` program, if there is one. `NIRUDAW_NIRUVAULT` names
/// another program (tests) or `none`.
pub fn program() -> Option<PathBuf> {
    program_from(
        std::env::var_os("NIRUDAW_NIRUVAULT"),
        std::env::var_os("PATH"),
    )
}

fn program_from(
    over: Option<std::ffi::OsString>,
    path: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    if let Some(v) = over {
        if v.is_empty() || v == "none" {
            return None;
        }
        let p = PathBuf::from(v);
        return p.is_file().then_some(p);
    }
    let path = path?;
    std::env::split_paths(&path)
        .map(|d| d.join("niruvault"))
        .find(|p| is_exec(p))
}

fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Lock {
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub since: i64,
}

/// The vault's answer to `open`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Answer {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub locked_by: Option<Lock>,
    #[serde(default)]
    pub message: String,
}

impl Answer {
    pub fn parse(out: &str) -> Answer {
        out.lines()
            .rev()
            .find_map(|l| serde_json::from_str::<Answer>(l.trim()).ok())
            .unwrap_or_else(|| Answer {
                action: "no-agent".into(),
                ..Answer::default()
            })
    }

    /// What NIRUDAW shows (text, warning), or nothing worth saying.
    pub fn text(&self) -> Option<(String, bool)> {
        if let Some(l) = &self.locked_by {
            let app = if l.app.is_empty() || l.app == "daw" {
                String::new()
            } else {
                format!(" in {}", app_name(&l.app))
            };
            return Some((
                format!("Open on {}{app} since {}", l.host, clock(l.since)),
                true,
            ));
        }
        match self.action.as_str() {
            "pulled" => Some(("Fetched the newest version from NIRUVAULT".into(), false)),
            "conflict" => Some((
                "Changed here and elsewhere: both kept, choose in NIRUVAULT".into(),
                true,
            )),
            "offline" => Some((
                "NIRUVAULT is not reachable: opened the copy on this computer".into(),
                false,
            )),
            "busy" => Some((
                "NIRUVAULT is still busy: opened the copy on this computer".into(),
                true,
            )),
            _ => None,
        }
    }
}

fn app_name(app: &str) -> String {
    match app {
        "nirudaw" => "NIRUDAW".into(),
        "reaper" => "REAPER".into(),
        other => other.to_string(),
    }
}

extern "C" {
    fn tzset();
}

/// "19:10" today, else "2026-12-22 19:10" (local time).
pub fn clock(t: i64) -> String {
    // SAFETY: localtime_r with valid pointers.
    let (now, then) = unsafe {
        let mut a: libc::tm = std::mem::zeroed();
        let mut b: libc::tm = std::mem::zeroed();
        let n: libc::time_t = libc::time(std::ptr::null_mut());
        let tt: libc::time_t = t as libc::time_t;
        tzset();
        libc::localtime_r(&n, &mut a);
        libc::localtime_r(&tt, &mut b);
        (a, b)
    };
    let hm = format!("{:02}:{:02}", then.tm_hour, then.tm_min);
    if now.tm_year == then.tm_year && now.tm_yday == then.tm_yday {
        hm
    } else {
        format!(
            "{:04}-{:02}-{:02} {hm}",
            then.tm_year + 1900,
            then.tm_mon + 1,
            then.tm_mday
        )
    }
}

/// Ask the vault about a project being opened, on a worker thread. The
/// answer arrives on the channel (also when the program fails: an empty
/// answer). None without NIRUVAULT.
pub fn open_async(dir: &Path) -> Option<mpsc::Receiver<Answer>> {
    let prog = program()?;
    let (tx, rx) = mpsc::channel();
    let dir = dir.to_path_buf();
    std::thread::Builder::new()
        .name("nirudaw-vault".into())
        .spawn(move || {
            let out = Command::new(prog)
                .arg("open")
                .arg(&dir)
                .args(["--app", "nirudaw", "--json", "--wait"])
                .arg(OPEN_WAIT_SECS.to_string())
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output();
            let a = match out {
                Ok(o) => Answer::parse(&String::from_utf8_lossy(&o.stdout)),
                Err(_) => Answer {
                    action: "no-agent".into(),
                    ..Answer::default()
                },
            };
            let _ = tx.send(a);
        })
        .ok()?;
    Some(rx)
}

/// Tell the vault about a save or a close, without waiting. Returns
/// whether a call was made.
pub fn notify(what: &str, dir: &Path) -> bool {
    let Some(prog) = program() else { return false };
    let child = Command::new(prog)
        .arg(what)
        .arg(dir)
        .args(["--app", "nirudaw"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        Ok(mut c) => {
            // Reap it off the engine's thread.
            let _ = std::thread::Builder::new()
                .name("nirudaw-vault-reap".into())
                .spawn(move || {
                    let _ = c.wait();
                });
            true
        }
        Err(_) => false,
    }
}

// 1.17 library sync
/// The longest NIRUDAW waits at its start for NIRUVAULT to put waiting
/// library changes in place (a busy or missing agent: it starts anyway).
pub const LIBRARY_WAIT_SECS: u64 = 3;

/// At the start, before any settings are read: NIRUVAULT puts library
/// changes from other computers in place now (presets, phrases, keys, desk
/// settings; see `crate::userlib`), as it never writes them while a NIRUDAW
/// runs. This process is told as the one starting, so it does not count
/// as running. Never waits longer than [`LIBRARY_WAIT_SECS`].
pub fn library_before_start() -> Option<String> {
    library_apply_with(&program()?, std::process::id(), LIBRARY_WAIT_SECS)
}

/// `niruvault library apply --pid PID --json` with `prog`; its answer, or
/// None when it failed or took too long (then it is stopped).
pub fn library_apply_with(prog: &Path, pid: u32, wait: u64) -> Option<String> {
    let mut child = Command::new(prog)
        .args(["library", "apply", "--json", "--pid"])
        .arg(pid.to_string())
        .arg("--wait")
        .arg(wait.saturating_sub(1).max(1).to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let until = std::time::Instant::now() + Duration::from_secs(wait);
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                use std::io::Read;
                let mut out = String::new();
                if let Some(mut o) = child.stdout.take() {
                    let _ = o.read_to_string(&mut out);
                }
                return st.success().then_some(out);
            }
            Ok(None) if std::time::Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// A pending `open`: the project waits for the vault's answer.
pub struct Pending {
    pub dir: PathBuf,
    pub autosave: bool,
    pub since: std::time::Instant,
    pub rx: mpsc::Receiver<Answer>,
}

impl Pending {
    /// The answer, a stand-in after the wait ran out, or None (still
    /// waiting).
    pub fn poll(&self) -> Option<Answer> {
        match self.rx.try_recv() {
            Ok(a) => Some(a),
            Err(mpsc::TryRecvError::Disconnected) => Some(Answer::default()),
            Err(mpsc::TryRecvError::Empty) => {
                if self.since.elapsed() > Duration::from_secs(OPEN_WAIT_SECS + 5) {
                    Some(Answer {
                        action: "busy".into(),
                        ..Answer::default()
                    })
                } else {
                    None
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_become_short_messages() {
        let a = Answer::parse(
            r#"{"ok":true,"project":"nirudaw/Song","action":"newest","locked_by":{"host":"niruxwork","app":"reaper","since":0,"expires":1},"message":"x"}"#,
        );
        let (t, warn) = a.text().unwrap();
        assert!(t.starts_with("Open on niruxwork in REAPER since "), "{t}");
        assert!(warn);
        let p = Answer::parse("noise\n{\"ok\":true,\"action\":\"pulled\"}\n");
        assert_eq!(
            p.text().unwrap().0,
            "Fetched the newest version from NIRUVAULT"
        );
        assert!(Answer::parse("{\"action\":\"conflict\"}")
            .text()
            .unwrap()
            .0
            .contains("both kept"));
        for quiet in ["newest", "new", "no-agent", "not-in-vault"] {
            let a = Answer {
                action: quiet.into(),
                ..Answer::default()
            };
            assert!(a.text().is_none(), "{quiet}");
        }
        assert_eq!(Answer::parse("garbage").action, "no-agent");
    }

    // 1.17 library sync
    #[test]
    fn the_start_asks_for_waiting_library_changes_and_never_hangs() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("nirudaw-vault-lib-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let args = d.join("args");
        let fake = d.join("niruvault");
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\necho \"$@\" > '{}'\necho '{{\"ok\":true,\"done\":2,\"waiting\":0}}'\n",
                args.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = library_apply_with(&fake, 4242, 3).unwrap();
        assert!(out.contains("\"done\":2"), "{out}");
        let a = std::fs::read_to_string(&args).unwrap();
        assert_eq!(a.trim(), "library apply --json --pid 4242 --wait 2");
        // A vault that hangs is stopped: the start goes on.
        std::fs::write(&fake, "#!/bin/sh\nsleep 30\n").unwrap();
        let t = std::time::Instant::now();
        assert!(library_apply_with(&fake, 1, 1).is_none());
        assert!(t.elapsed() < Duration::from_secs(3));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn none_or_no_program_means_no_calls() {
        let empty = std::env::temp_dir().join(format!("nirudaw-vault-{}", std::process::id()));
        std::fs::create_dir_all(&empty).unwrap();
        assert!(program_from(Some("none".into()), None).is_none());
        assert!(program_from(Some("".into()), None).is_none());
        assert!(program_from(None, Some(empty.clone().into_os_string())).is_none());
        let fake = empty.join("niruvault");
        std::fs::write(&fake, "#!/bin/sh\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            program_from(None, Some(empty.clone().into_os_string())),
            Some(fake.clone())
        );
        assert_eq!(
            program_from(Some(fake.clone().into_os_string()), None),
            Some(fake)
        );
        let _ = std::fs::remove_dir_all(empty);
    }
}

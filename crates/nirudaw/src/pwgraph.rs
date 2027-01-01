//! 1.17: is PipeWire's graph still running after a perf test?
//!
//! On othala a perf run left the graph stuck: the Scarlett's node said
//! "running" and ALSA's pointer moved, but its driver ran no cycles
//! (`pw-top` showed QUANT 0) while the browser's streams waited on it, and
//! no program had sound until PipeWire was restarted. `nirudaw perf-gate`
//! (and the tests that use the desktop's PipeWire) now play a second of
//! silence after their runs and look at `pw-top`: a driver that takes the
//! probe and runs cycles is fine; a stuck one is restarted with NIRUX's
//! `fixaudio` (or the systemd user services) and looked at again, and the
//! result is said loudly.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The probe's node name, as `pw-top` shows it.
pub const PROBE: &str = "nirudaw-graph-probe";

/// A driver of the graph that has running streams.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Driver {
    /// It runs cycles of this many frames.
    Runs { name: String, quantum: u32 },
    /// It runs no cycles while this many streams wait on it.
    Stuck { name: String, streams: u32 },
}

/// The drivers with running streams in the last refresh of `pw-top -b`;
/// with `want`, only those one of whose streams has that name.
pub fn parse(pw_top: &str, want: Option<&str>) -> Vec<Driver> {
    struct D {
        name: String,
        quantum: u32,
        running: u32,
        hit: bool,
    }
    let mut ds: Vec<D> = Vec::new();
    for line in pw_top.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 2 && f[0] == "S" && f[1] == "ID" {
            ds.clear();
            continue;
        }
        if f.len() < 4 || f[1].parse::<u32>().is_err() {
            continue;
        }
        let Ok(q) = f[2].parse::<u32>() else { continue };
        let name = f.last().copied().unwrap_or_default().to_string();
        if line.contains(" + ") {
            if let Some(d) = ds.last_mut() {
                if f[0] == "R" {
                    d.running += 1;
                }
                if want == Some(name.as_str()) {
                    d.hit = true;
                }
            }
            continue;
        }
        ds.push(D {
            name,
            quantum: q,
            running: 0,
            hit: false,
        });
    }
    ds.into_iter()
        .filter(|d| d.running > 0 && (want.is_none() || d.hit))
        .map(|d| {
            if d.quantum == 0 {
                Driver::Stuck {
                    name: d.name,
                    streams: d.running,
                }
            } else {
                Driver::Runs {
                    name: d.name,
                    quantum: d.quantum,
                }
            }
        })
        .collect()
}

fn wait_output(mut child: Child, limit: Duration) -> Option<String> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let mut out = String::new();
    use std::io::Read;
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    Some(out)
}

/// A command, in the PipeWire runtime folder `rt` when given.
fn cmd(prog: impl AsRef<std::ffi::OsStr>, rt: Option<&Path>) -> Command {
    let mut c = Command::new(prog);
    if let Some(rt) = rt {
        c.env("XDG_RUNTIME_DIR", rt);
    }
    c
}

/// `pw-top -b -n 2` now (at most 5 s); None without pw-top.
pub fn pw_top(rt: Option<&Path>) -> Option<String> {
    let child = cmd("pw-top", rt)
        .args(["-b", "-n", "2"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    wait_output(child, Duration::from_secs(5))
}

/// A silent 48 kHz, 16-bit stereo WAV of `secs` seconds.
pub fn silence_wav(path: &Path, secs: u32) -> std::io::Result<()> {
    let data = secs * 48_000 * 4;
    let mut f = std::fs::File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&(data + 36).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&48_000u32.to_le_bytes())?;
    f.write_all(&192_000u32.to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data.to_le_bytes())?;
    f.write_all(&vec![0u8; data as usize])?;
    Ok(())
}

/// What the probe found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    /// The default output took it and runs (driver, frames).
    Runs(String, u32),
    /// Its driver runs no cycles.
    Stuck(String),
    /// No driver took it in time (no PipeWire, no output).
    Nothing,
    /// pw-play or pw-top is missing: not looked at.
    Skipped,
}

/// Play silence to the default output and look until its driver runs.
pub fn probe(wait: Duration, rt: Option<&Path>) -> Probe {
    let dir = std::env::temp_dir().join(format!("nirudaw-graph-{}", std::process::id()));
    if std::fs::create_dir_all(&dir).is_err() {
        return Probe::Skipped;
    }
    let wav = dir.join("silence.wav");
    let secs = wait.as_secs() as u32 + 2;
    if silence_wav(&wav, secs).is_err() {
        let _ = std::fs::remove_dir_all(&dir);
        return Probe::Skipped;
    }
    let props = format!("{{ node.name = {PROBE} media.name = {PROBE} }}");
    let play = cmd("pw-play", rt)
        .arg("-P")
        .arg(&props)
        .arg(&wav)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut play) = play else {
        let _ = std::fs::remove_dir_all(&dir);
        return Probe::Skipped;
    };
    let start = Instant::now();
    let mut found = Probe::Nothing;
    while start.elapsed() < wait {
        std::thread::sleep(Duration::from_millis(700));
        let Some(top) = pw_top(rt) else {
            found = Probe::Skipped;
            break;
        };
        match parse(&top, Some(PROBE)).into_iter().next() {
            Some(Driver::Runs { name, quantum }) => {
                found = Probe::Runs(name, quantum);
                break;
            }
            Some(Driver::Stuck { name, .. }) => found = Probe::Stuck(name),
            None => {}
        }
    }
    let _ = play.kill();
    let _ = play.wait();
    let _ = std::fs::remove_dir_all(&dir);
    found
}

fn fixaudio() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join("fixaudio"))
        .find(|p| p.is_file())
}

/// Restart PipeWire: NIRUX's `fixaudio` (it knows Void and studio mode),
/// else the systemd user services. The words of what ran.
pub fn restart(rt: Option<&Path>) -> Result<String, String> {
    let (what, mut cmd) = match fixaudio() {
        Some(p) => ("fixaudio", cmd(p, rt)),
        None => {
            let mut c = cmd("systemctl", rt);
            c.args([
                "--user",
                "restart",
                "pipewire",
                "pipewire-pulse",
                "wireplumber",
            ]);
            (
                "systemctl --user restart pipewire pipewire-pulse wireplumber",
                c,
            )
        }
    };
    let child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{what}: {e}"))?;
    let out = wait_output(child, Duration::from_secs(40)).unwrap_or_default();
    Ok(format!("{what}: {}", out.trim().replace('\n', "; ")))
}

/// After a run on the desktop's PipeWire: look, restore a stuck graph,
/// and say so loudly. Ok with a line when the graph runs (restored or
/// not), Err when it is still stuck. `NIRUDAW_NO_GRAPH_CHECK=1` skips it.
pub fn check_after_run(who: &str) -> Result<String, String> {
    check_after_run_in(who, None)
}

/// `check_after_run` on the PipeWire of runtime folder `rt` (tests).
pub fn check_after_run_in(who: &str, rt: Option<&Path>) -> Result<String, String> {
    if std::env::var("NIRUDAW_NO_GRAPH_CHECK").as_deref() == Ok("1") {
        return Ok(format!(
            "{who}: PipeWire graph not checked (NIRUDAW_NO_GRAPH_CHECK=1)"
        ));
    }
    match probe(Duration::from_secs(6), rt) {
        Probe::Runs(name, q) => Ok(format!("{who}: PipeWire graph runs ({name}, {q} frames)")),
        Probe::Skipped => Ok(format!(
            "{who}: PipeWire graph not checked (no pw-play or pw-top)"
        )),
        Probe::Nothing => Ok(format!(
            "{who}: PipeWire graph: no output took the probe (no sound device?)"
        )),
        Probe::Stuck(name) => {
            eprintln!(
                "{who}: WARNING: PIPEWIRE GRAPH STUCK after the run: {name} runs no cycles; restarting PipeWire"
            );
            let did = restart(rt).unwrap_or_else(|e| e);
            match probe(Duration::from_secs(10), rt) {
                Probe::Runs(n, q) => Ok(format!(
                    "{who}: WARNING: the PipeWire graph was stuck after the run and was restored ({did}); {n} runs again at {q} frames"
                )),
                other => Err(format!(
                    "{who}: PIPEWIRE GRAPH STILL STUCK after the run and a restart ({did}): {other:?}; run fixaudio, or unplug and plug in the interface"
                )),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STUCK: &str = "\
S   ID  QUANT   RATE    WAIT    BUSY   W/Q   B/Q  ERR FORMAT           NAME
S   30      0      0    ---     ---   ---   ---     0                  Dummy-Driver
S   ID  QUANT   RATE    WAIT    BUSY   W/Q   B/Q  ERR FORMAT           NAME
R   58      0      0    ---     ---   ---   ---     0    S32LE 4 48000 alsa_output.usb-Focusrite.pro-output-0
R   91      0      0    ---     ---   ---   ---     0    F32LE 2 48000  + Helium
R   92      0      0    ---     ---   ---   ---     0    F32LE 2 48000  + nirudaw-graph-probe
S   70      0      0    ---     ---   ---   ---     0                  alsa_output.pci.analog-stereo
";
    const RUNS: &str = "\
S   ID  QUANT   RATE    WAIT    BUSY   W/Q   B/Q  ERR FORMAT           NAME
R   58    128  48000  12.1us  40.3us  0.01  0.02    0    S32LE 4 48000 alsa_output.usb-Focusrite.pro-output-0
R   93      0      0   1.3us   2.6us  0.00  0.00    0    S16LE 2 48000  + nirudaw-graph-probe
S   70      0      0    ---     ---   ---   ---     0                  alsa_output.pci.analog-stereo
";

    #[test]
    fn a_stuck_graph_is_told_from_a_running_and_an_idle_one() {
        assert_eq!(
            parse(STUCK, None),
            vec![Driver::Stuck {
                name: "alsa_output.usb-Focusrite.pro-output-0".into(),
                streams: 2
            }]
        );
        assert_eq!(
            parse(RUNS, Some(PROBE)),
            vec![Driver::Runs {
                name: "alsa_output.usb-Focusrite.pro-output-0".into(),
                quantum: 128
            }]
        );
        // Only the last refresh counts, and an idle device is not stuck.
        let idle = "S   ID  QUANT   RATE    WAIT    BUSY   W/Q   B/Q  ERR FORMAT           NAME\n\
                    S   70      0      0    ---     ---   ---   ---     0                  alsa_output.pci.analog-stereo\n";
        assert!(parse(&format!("{STUCK}{idle}"), None).is_empty());
        assert!(parse(RUNS, Some("Helium")).is_empty());
    }

    #[test]
    fn the_probe_is_a_real_silent_wav() {
        let p = std::env::temp_dir().join(format!("nirudaw-wav-{}.wav", std::process::id()));
        silence_wav(&p, 1).unwrap();
        let b = std::fs::read(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(&b[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes([b[24], b[25], b[26], b[27]]), 48_000);
        assert_eq!(b.len(), 44 + 192_000);
        assert!(b[44..].iter().all(|&x| x == 0));
    }
}

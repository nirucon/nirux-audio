//! 1.15 perf: keep the CPUs out of their deepest idle states while the
//! engine plays, records or listens to an input, through the kernel's
//! PM QoS request file `/dev/cpu_dma_latency` (docs/NIRUDAW-DESIGN.md,
//! "Waking in time").
//!
//! At 128 frames a block lasts 2.7 ms and the audio thread sleeps between
//! blocks. A core that went into a deep idle state (C3 to C10) takes up to
//! a millisecond to wake, so the block starts that much late: measured on
//! an i7-11700K, the audio thread woke 170 us late (p50), 230 us at worst,
//! and 9 us / 20 us with a 50 us limit. The request holds while the file
//! stays open; closing it (or the engine ending) lets the CPUs sleep
//! deeply again. Only where the system allows it: the file is root's
//! unless a rule gives the audio group write access; otherwise nothing
//! changes and the CPU popover says so.
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

/// The default limit (us): shallow idle states (C1, C1E) stay allowed.
pub const DEFAULT_US: u32 = 50;

/// What the engine asked for and got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wake {
    /// No request (stopped and nothing listening, or turned off).
    #[default]
    Off,
    /// The CPUs wake within this many microseconds.
    Held(u32),
    /// The system does not allow it (no write access to the file).
    Denied,
}

#[derive(Default)]
pub struct CpuWake {
    file: Option<File>,
    pub state: Wake,
    /// The last request that was refused (not asked again for it).
    denied_for: Option<u32>,
    /// Another file than the system's (tests).
    at: Option<PathBuf>,
}

/// The PM QoS file (`NIRUDAW_CPU_DMA_LATENCY` in tests).
fn path() -> PathBuf {
    std::env::var_os("NIRUDAW_CPU_DMA_LATENCY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/dev/cpu_dma_latency"))
}

impl CpuWake {
    /// Hold a limit of `want` us (None: none). Called on the control
    /// thread, about once a second; it only opens, writes or closes the
    /// file when the wish changes, and a refusal is not asked again until
    /// the wish changes.
    pub fn set(&mut self, want: Option<u32>) {
        match want {
            None => {
                self.file = None;
                self.denied_for = None;
                self.state = Wake::Off;
            }
            Some(us) => {
                if self.state == Wake::Held(us) || self.denied_for == Some(us) {
                    return;
                }
                self.file = None;
                let at = self.at.clone().unwrap_or_else(path);
                let f = std::fs::OpenOptions::new().write(true).open(at);
                // The kernel reads one binary 32-bit value.
                let held = f.and_then(|mut f| {
                    f.write_all(&(us as i32).to_ne_bytes())?;
                    Ok(f)
                });
                match held {
                    Ok(f) => {
                        self.file = Some(f);
                        self.denied_for = None;
                        self.state = Wake::Held(us);
                    }
                    Err(_) => {
                        self.denied_for = Some(us);
                        self.state = Wake::Denied;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_is_written_once_and_dropped_when_done() {
        let d = std::env::temp_dir().join(format!("nirudaw-cpuwake-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("cpu_dma_latency");
        std::fs::write(&f, b"").unwrap();
        let mut w = CpuWake {
            at: Some(f.clone()),
            ..CpuWake::default()
        };
        w.set(Some(50));
        assert_eq!(w.state, Wake::Held(50));
        assert_eq!(std::fs::read(&f).unwrap(), 50i32.to_ne_bytes());
        // The same wish again: nothing new is written.
        std::fs::write(&f, b"").unwrap();
        w.set(Some(50));
        assert!(std::fs::read(&f).unwrap().is_empty());
        w.set(None);
        assert_eq!(w.state, Wake::Off);
        assert!(w.file.is_none());
        // A file it may not write: denied, and not tried again.
        w.at = Some(d.join("missing/cpu_dma_latency"));
        w.set(Some(20));
        assert_eq!(w.state, Wake::Denied);
        w.set(Some(20));
        assert_eq!(w.state, Wake::Denied);
        let _ = std::fs::remove_dir_all(d);
    }
}

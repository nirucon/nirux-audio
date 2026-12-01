//! The monitor section of the app: what the speakers get after the
//! master and its meters (mono, side, mid, swap, polarity, dim, mute, the
//! monitor volume and the calibration noise). The settings live in
//! atomics the window writes and the audio thread reads; they belong to
//! the room, not the project, so they are kept in the app's own file
//! (`$XDG_DATA_HOME/nirux-audio/nirumasterlab/monitor.toml`).
use niruaudio::shared::AtomicF32;
use nirumasterlab_core::monitor::{
    Calibration, ListenSim, Monitor, MonitorMode, MonitorSettings, NoiseRoute, PinkNoise, SimFilter,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

pub const MODES: [(MonitorMode, &str); 5] = [
    (MonitorMode::Stereo, "STEREO"),
    (MonitorMode::Mono, "MONO"),
    (MonitorMode::Mid, "MID"),
    (MonitorMode::Side, "SIDE"),
    (MonitorMode::Swap, "L/R SWAP"),
];

/// The monitor settings shared by the window and the audio thread.
pub struct Shared {
    pub mode: AtomicU32,
    pub pol_l: AtomicBool,
    pub pol_r: AtomicBool,
    pub dim: AtomicBool,
    pub mute: AtomicBool,
    pub volume: AtomicF32,
    pub dim_db: AtomicF32,
    pub ref_dbfs: AtomicF32,
    pub ref_spl: AtomicF32,
    pub target_spl: AtomicF32,
    /// Calibration noise: 0 off, 1 both, 2 left, 3 right.
    pub noise: AtomicU32,
    /// The listening simulation (`ListenSim::ALL` index; never saved: a
    /// simulation is a moment's check, the app starts on the speakers).
    pub sim: AtomicU32,
}

impl Default for Shared {
    fn default() -> Self {
        let d = MonitorSettings::default();
        Shared {
            mode: AtomicU32::new(0),
            pol_l: AtomicBool::new(false),
            pol_r: AtomicBool::new(false),
            dim: AtomicBool::new(false),
            mute: AtomicBool::new(false),
            volume: AtomicF32::new(0.0),
            dim_db: AtomicF32::new(d.dim_db),
            ref_dbfs: AtomicF32::new(d.calibration.ref_dbfs),
            ref_spl: AtomicF32::new(d.calibration.ref_spl),
            target_spl: AtomicF32::new(d.calibration.target_spl),
            noise: AtomicU32::new(0),
            sim: AtomicU32::new(0),
        }
    }
}

pub fn shared() -> &'static Arc<Shared> {
    static S: OnceLock<Arc<Shared>> = OnceLock::new();
    S.get_or_init(|| {
        let s = Arc::new(Shared::default());
        s.load();
        s
    })
}

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join("nirux-audio/nirumasterlab/monitor.toml"))
}

impl Shared {
    pub fn settings(&self) -> MonitorSettings {
        MonitorSettings {
            mode: MODES[(self.mode.load(Ordering::Relaxed) as usize).min(4)].0,
            polarity_l: self.pol_l.load(Ordering::Relaxed),
            polarity_r: self.pol_r.load(Ordering::Relaxed),
            dim: self.dim.load(Ordering::Relaxed),
            dim_db: self.dim_db.get(),
            mute: self.mute.load(Ordering::Relaxed),
            volume_db: self.volume.get(),
            calibration: self.calibration(),
        }
    }

    pub fn calibration(&self) -> Calibration {
        Calibration {
            ref_dbfs: self.ref_dbfs.get(),
            ref_spl: self.ref_spl.get(),
            target_spl: self.target_spl.get(),
        }
    }

    /// The estimated listening SPL of program at `lufs`.
    pub fn spl_of(&self, lufs: f32) -> f32 {
        nirumasterlab_core::monitor::spl_of(lufs, &self.calibration(), self.volume.get())
    }

    /// The loudness that plays at the target SPL (the meters' marker).
    pub fn target_lufs(&self) -> f32 {
        nirumasterlab_core::monitor::lufs_for_target(&self.calibration(), self.volume.get())
    }

    /// Read the room's settings (the volume, dim level and calibration;
    /// the mode, dim and mute always start off).
    pub fn load(&self) {
        let Some(p) = path() else { return };
        let Ok(text) = std::fs::read_to_string(p) else {
            return;
        };
        let Ok(doc) = nirumasterlab_core::toml::parse(&text) else {
            return;
        };
        let t = doc.table("").cloned().unwrap_or_default();
        let get = |k: &str, a: &AtomicF32, lo: f64, hi: f64| {
            a.set(t.num(k, a.get() as f64).clamp(lo, hi) as f32);
        };
        get("volume", &self.volume, -60.0, 12.0);
        get("dim_db", &self.dim_db, -40.0, -3.0);
        get("ref_dbfs", &self.ref_dbfs, -40.0, -6.0);
        get("ref_spl", &self.ref_spl, 60.0, 100.0);
        get("target_spl", &self.target_spl, 60.0, 95.0);
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        let _ = std::fs::create_dir_all(p.parent().unwrap_or(std::path::Path::new(".")));
        let text = format!(
            "# NIRUMASTERLAB monitor calibration (this room)\nvolume = {}\ndim_db = {}\nref_dbfs = {}\nref_spl = {}\ntarget_spl = {}\n",
            self.volume.get(),
            self.dim_db.get(),
            self.ref_dbfs.get(),
            self.ref_spl.get(),
            self.target_spl.get()
        );
        let _ = std::fs::write(p, text);
    }
}

/// The audio thread's half: the monitor matrix and the calibration noise.
pub struct Live {
    mon: Monitor,
    sim: SimFilter,
    noise: PinkNoise,
    noise_level: f32,
    shared: Arc<Shared>,
}

impl Live {
    pub fn new(sr: f32) -> Self {
        let shared = shared().clone();
        let s = shared.settings();
        let mut mon = Monitor::new(sr);
        mon.reset(&s);
        Live {
            mon,
            sim: SimFilter::new(sr),
            noise: PinkNoise::new(0x5eed, s.calibration.ref_dbfs),
            noise_level: s.calibration.ref_dbfs,
            shared,
        }
    }

    /// Whether the calibration noise plays (it plays without the transport).
    pub fn noise_on(&self) -> bool {
        self.shared.noise.load(Ordering::Relaxed) != 0
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let s = self.shared.settings();
        let noise = self.shared.noise.load(Ordering::Relaxed);
        if noise != 0 {
            if self.noise_level != s.calibration.ref_dbfs {
                self.noise_level = s.calibration.ref_dbfs;
                self.noise.set_level(self.noise_level);
            }
            self.noise.route = match noise {
                2 => NoiseRoute::Left,
                3 => NoiseRoute::Right,
                _ => NoiseRoute::Both,
            };
            self.noise.process(l, r);
            // The noise is calibrated at volume 0 dB through the stereo
            // path: only the volume, dim and mute apply.
            let ns = MonitorSettings {
                mode: MonitorMode::Stereo,
                polarity_l: false,
                polarity_r: false,
                ..s
            };
            self.mon.process(&ns, l, r);
            return;
        }
        // The simulation first (what the small speaker plays), then the
        // monitor matrix and volume.
        let sim = ListenSim::from_index(self.shared.sim.load(Ordering::Relaxed));
        self.sim.process(sim, l, r);
        self.mon.process(&s, l, r);
    }
}

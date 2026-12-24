//! 1.5.2 perf-ui: what this machine can do, measured once at the first
//! start (a few hundred milliseconds, on a thread) and kept in
//! settings.json: the cores and their topology, the vector units, a DSP
//! kernel's speed and a reference UI frame. From that a profile, LIGHT,
//! STANDARD or FULL, suggests the buffer, the worker threads, the UI frame
//! rate, the meter rate and the waveform detail. A setting the user chose
//! always wins over a suggestion; RE-MEASURE in Settings measures again.
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// The measurement's format: an older one is measured again.
pub const VERSION: u32 = 1;

/// The UI never draws slower than this while playing: the meters (peak
/// hold, clip lamps) need it to read right.
pub const MIN_FPS: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Light,
    #[default]
    Standard,
    Full,
}

impl Profile {
    pub fn name(self) -> &'static str {
        match self {
            Profile::Light => "LIGHT",
            Profile::Standard => "STANDARD",
            Profile::Full => "FULL",
        }
    }
}

/// The processor as this process sees it (an affinity mask counts: a
/// `taskset` to two cores is a two-core machine).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cpu {
    pub model: String,
    /// Physical cores.
    pub cores: usize,
    /// Hardware threads.
    pub threads: usize,
    pub avx2: bool,
    pub fma: bool,
    pub avx512: bool,
}

impl Cpu {
    /// "AVX-512", "AVX2" or "SSE2": the widest vector unit.
    pub fn simd(&self) -> &'static str {
        if self.avx512 {
            "AVX-512"
        } else if self.avx2 {
            "AVX2"
        } else {
            "SSE2"
        }
    }
}

/// The measurement kept in settings.json.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    pub version: u32,
    pub cpu: Cpu,
    /// The DSP kernel on one core: nanoseconds per sample.
    pub dsp_ns: f64,
    /// The reference UI frame at 1920x1080 (ms, `ui::bench::reference_frame_ms`).
    pub ui_ms: f64,
    pub profile: Profile,
    /// When (seconds since the epoch).
    pub at: u64,
}

/// What a profile suggests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// The buffer for a device NIRUDAW has no setting for yet.
    pub buffer: u32,
    /// Worker threads for the tracks.
    pub workers: usize,
    /// The UI's frame rate while playing.
    pub ui_fps: u32,
    /// How often the meters are drawn.
    pub meter_fps: u32,
    /// Waveform points per pixel (1: every pixel; 0.5: every second).
    pub wave_detail: f32,
}

/// The processor: model, cores, threads and vector units.
pub fn cpu() -> Cpu {
    // The CPUs this process may run on (not a cgroup's CPU quota, which
    // the standard library counts: a quota slows a machine, it does not
    // take its cores away).
    let threads = match allowed_cpus().len() {
        0 => std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        n => n,
    };
    let mut model = String::new();
    if let Ok(t) = std::fs::read_to_string("/proc/cpuinfo") {
        if let Some(l) = t.lines().find(|l| l.starts_with("model name")) {
            model = l.split(':').nth(1).unwrap_or("").trim().to_string();
        }
    }
    Cpu {
        model,
        cores: physical_cores().unwrap_or(threads).clamp(1, threads),
        threads,
        avx2: feature("avx2"),
        fma: feature("fma"),
        avx512: feature("avx512f"),
    }
}

#[cfg(target_arch = "x86_64")]
fn feature(f: &str) -> bool {
    match f {
        "avx2" => std::arch::is_x86_feature_detected!("avx2"),
        "fma" => std::arch::is_x86_feature_detected!("fma"),
        "avx512f" => std::arch::is_x86_feature_detected!("avx512f"),
        _ => false,
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn feature(_: &str) -> bool {
    false
}

/// The CPUs this process may run on.
fn allowed_cpus() -> Vec<usize> {
    // SAFETY: sched_getaffinity fills a zeroed cpu_set_t of our own.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        if libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) != 0 {
            return Vec::new();
        }
        (0..libc::CPU_SETSIZE as usize)
            .filter(|&i| libc::CPU_ISSET(i, &set))
            .collect()
    }
}

/// Physical cores among the allowed CPUs (threads that share a core count
/// once), from sysfs.
fn physical_cores() -> Option<usize> {
    let mut seen = std::collections::HashSet::new();
    for i in allowed_cpus() {
        let base = format!("/sys/devices/system/cpu/cpu{i}/topology");
        let read = |f: &str| std::fs::read_to_string(format!("{base}/{f}")).ok();
        let core = read("core_id")?;
        let pkg = read("physical_package_id").unwrap_or_default();
        seen.insert((pkg.trim().to_string(), core.trim().to_string()));
    }
    (!seen.is_empty()).then_some(seen.len())
}

/// Running on battery: a battery discharging and no mains power online.
pub fn on_battery() -> bool {
    on_battery_in(std::path::Path::new("/sys/class/power_supply"))
}

pub fn on_battery_in(dir: &std::path::Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    let mut discharging = false;
    for e in rd.flatten() {
        let p = e.path();
        let read = |f: &str| {
            std::fs::read_to_string(p.join(f))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        match read("type").as_str() {
            "Mains" if read("online") == "1" => return false,
            "Battery" if read("status") == "Discharging" => discharging = true,
            _ => {}
        }
    }
    discharging
}

/// The DSP kernel: a stereo chain like a channel strip (two biquads, a
/// soft clipper and a one-pole smoother) over 256-frame blocks, about
/// `budget` long. Nanoseconds per sample, the best of three runs.
pub fn dsp_ns(budget: Duration) -> f64 {
    let block = 256;
    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    let mut best = f64::MAX;
    let mut phase = 0.0f32;
    let mut st = [0.0f32; 12];
    for _ in 0..3 {
        let t0 = Instant::now();
        let mut samples = 0u64;
        while t0.elapsed() < budget / 3 {
            for _ in 0..16 {
                for (i, (a, b)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
                    phase += 0.031;
                    if phase > std::f32::consts::TAU {
                        phase -= std::f32::consts::TAU;
                    }
                    *a = (phase + i as f32 * 1e-4).sin() * 0.7;
                    *b = *a * 0.9;
                }
                for x in [&mut l, &mut r] {
                    for v in x.iter_mut() {
                        // Biquad 1 (a low shelf), biquad 2 (a peak).
                        let y = 0.98 * *v - 1.9 * st[0] + 0.92 * st[1] + 1.88 * st[2] - 0.9 * st[3];
                        st[1] = st[0];
                        st[0] = *v;
                        st[3] = st[2];
                        st[2] = y;
                        let z = 1.02 * y - 1.7 * st[4] + 0.75 * st[5] + 1.69 * st[6] - 0.77 * st[7];
                        st[5] = st[4];
                        st[4] = y;
                        st[7] = st[6];
                        st[6] = z;
                        // Soft clip and smoothing.
                        let c = z / (1.0 + z.abs());
                        st[8] += 0.05 * (c - st[8]);
                        *v = st[8];
                    }
                }
                samples += 2 * block as u64;
            }
        }
        let ns = t0.elapsed().as_nanos() as f64 / samples.max(1) as f64;
        best = best.min(ns);
    }
    std::hint::black_box(&st);
    best
}

/// The profile for a machine.
pub fn choose(cpu: &Cpu, dsp_ns: f64, ui_ms: f64) -> Profile {
    // An old dual core (an X240: 2 cores, 4 threads) or a slow kernel or
    // frame: LIGHT. Six cores or more with AVX2 and fast frames: FULL.
    // (othala, a Xeon W-1250, measures about 7 ns and 28 ms.)
    if cpu.cores <= 2 || cpu.threads <= 2 || dsp_ns > 16.0 || ui_ms > 60.0 {
        Profile::Light
    } else if cpu.cores >= 6 && cpu.avx2 && dsp_ns < 12.0 && ui_ms < 40.0 {
        Profile::Full
    } else {
        Profile::Standard
    }
}

/// What a profile suggests on `cpu`.
pub fn tuning(p: Profile, cpu: &Cpu) -> Tuning {
    let spare = cpu.threads.saturating_sub(1).min(7);
    match p {
        Profile::Light => Tuning {
            buffer: 512,
            // One per physical core but the audio thread's.
            workers: cpu.cores.saturating_sub(1).max(1).min(spare),
            ui_fps: 24,
            meter_fps: 24,
            wave_detail: 0.5,
        },
        Profile::Standard => Tuning {
            buffer: 256,
            workers: spare,
            ui_fps: 30,
            meter_fps: 30,
            wave_detail: 1.0,
        },
        Profile::Full => Tuning {
            buffer: 128,
            workers: spare,
            ui_fps: 30,
            meter_fps: 30,
            wave_detail: 1.0,
        },
    }
}

/// Measure: the processor, the DSP kernel (about 150 ms) and `ui_ms`
/// (measured by the caller, which has the fonts).
pub fn measure(ui_ms: f64) -> Machine {
    let cpu = cpu();
    let dsp = dsp_ns(Duration::from_millis(150));
    let profile = choose(&cpu, dsp, ui_ms);
    Machine {
        version: VERSION,
        cpu,
        dsp_ns: dsp,
        ui_ms,
        profile,
        at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    }
}

/// The line Settings shows: "This machine: 2 cores (4 threads), AVX2,
/// LIGHT profile".
pub fn line(m: &Machine) -> String {
    let c = &m.cpu;
    let cores = if c.threads > c.cores {
        format!("{} cores ({} threads)", c.cores, c.threads)
    } else {
        format!("{} cores", c.cores)
    };
    format!(
        "This machine: {cores}, {}, {} profile",
        c.simd(),
        m.profile.name()
    )
}

/// The measurement in settings.json, when it is this version.
pub fn stored() -> Option<Machine> {
    crate::devices::Settings::load()
        .machine
        .filter(|m| m.version == VERSION)
}

/// Keep `m` in settings.json (the rest of the file as it is).
pub fn store(m: &Machine) -> Result<(), String> {
    let mut s = crate::devices::Settings::load();
    s.machine = Some(m.clone());
    s.save()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpu_of(cores: usize, threads: usize, avx2: bool) -> Cpu {
        Cpu {
            model: String::new(),
            cores,
            threads,
            avx2,
            fma: avx2,
            avx512: false,
        }
    }

    #[test]
    fn an_x240_is_light_and_a_six_core_is_full() {
        // The owner's ThinkPad X240: Haswell, 2 cores, 4 threads, AVX2.
        let x240 = cpu_of(2, 4, true);
        assert_eq!(choose(&x240, 2.5, 5.0), Profile::Light);
        let t = tuning(Profile::Light, &x240);
        assert_eq!((t.buffer, t.workers, t.ui_fps), (512, 1, 24));
        assert!(t.meter_fps >= MIN_FPS && t.ui_fps >= MIN_FPS);
        // othala: 6 cores, 12 threads, AVX2.
        let othala = cpu_of(6, 12, true);
        assert_eq!(choose(&othala, 7.1, 28.0), Profile::Full);
        assert_eq!(tuning(Profile::Full, &othala).workers, 7);
        // Four cores, or a slow frame on six: STANDARD.
        assert_eq!(choose(&cpu_of(4, 8, true), 1.5, 3.0), Profile::Standard);
        assert_eq!(choose(&cpu_of(6, 12, true), 7.0, 45.0), Profile::Standard);
        assert_eq!(choose(&cpu_of(8, 16, true), 20.0, 3.0), Profile::Light);
    }

    #[test]
    fn the_line_says_cores_threads_simd_and_profile() {
        let m = Machine {
            version: VERSION,
            cpu: cpu_of(2, 4, true),
            dsp_ns: 2.0,
            ui_ms: 5.0,
            profile: Profile::Light,
            at: 0,
        };
        assert_eq!(
            line(&m),
            "This machine: 2 cores (4 threads), AVX2, LIGHT profile"
        );
        let json = serde_json::to_string(&m).unwrap();
        assert!(json.contains("\"light\""), "{json}");
        let back: Machine = serde_json::from_str(&json).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn the_processor_and_the_kernel_measure() {
        let c = cpu();
        assert!(c.cores >= 1 && c.threads >= c.cores);
        let ns = dsp_ns(Duration::from_millis(30));
        assert!(ns > 0.0 && ns < 1000.0, "{ns}");
    }

    #[test]
    fn battery_is_a_discharging_battery_without_mains() {
        let d = std::env::temp_dir().join(format!("nirudaw-ps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let put = |dev: &str, f: &str, v: &str| {
            std::fs::create_dir_all(d.join(dev)).unwrap();
            std::fs::write(d.join(dev).join(f), v).unwrap();
        };
        assert!(!on_battery_in(&d));
        put("BAT0", "type", "Battery\n");
        put("BAT0", "status", "Discharging\n");
        assert!(on_battery_in(&d));
        put("AC", "type", "Mains\n");
        put("AC", "online", "1\n");
        assert!(!on_battery_in(&d));
        put("AC", "online", "0\n");
        assert!(on_battery_in(&d));
        let _ = std::fs::remove_dir_all(&d);
    }
}

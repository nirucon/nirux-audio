//! The processor's layout and where NIRUDAW's own real-time threads run
//! (1.5.2, docs/NIRUDAW-DESIGN.md "Processor and threads").
//!
//! Read once from sysfs (`/sys/devices/system/cpu`), limited to the CPUs
//! this process may use (so `taskset` is honoured):
//! - each logical CPU's physical core (`topology/thread_siblings_list`),
//!   its last-level cache group (`cache/index3/shared_cpu_list`) and how
//!   fast it is: Intel hybrid parts list their performance cores in
//!   `/sys/devices/cpu_core/cpus`; AMD (and others) rank cores by
//!   `acpi_cppc/highest_perf`, else by `cpufreq/cpuinfo_max_freq`;
//! - the fast cores are those within 15 % of the fastest; of them the
//!   cache group with the most physical cores is used, so the workers
//!   share one L3 (one CCX/CCD);
//! - one worker per physical core of that group, less one for the audio
//!   thread itself, at most 7 (`auto_workers`).
//!
//! Only NIRUDAW's own threads are pinned (`sched_setaffinity` on the
//! calling thread); no system or PipeWire setting is touched.
//! `NIRUDAW_PIN=0` turns pinning off.
use std::path::Path;

/// One logical CPU.
#[derive(Clone, Debug, PartialEq)]
pub struct Cpu {
    pub id: usize,
    /// The physical core: the lowest id among its SMT siblings.
    pub core: usize,
    /// The last-level cache group: the lowest id sharing its L3.
    pub l3: usize,
    /// How fast it is (any unit; only compared with the others).
    pub perf: u64,
}

/// The CPUs this process may use.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Topo {
    pub cpus: Vec<Cpu>,
    /// The fast/slow ranking came from Intel's hybrid core list.
    pub hybrid: bool,
}

/// Where the real-time threads go.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Logical CPUs for the audio thread (the chosen fast cores, every
    /// SMT sibling).
    pub audio: Vec<usize>,
    /// Per worker: the logical CPUs of its own physical core.
    pub workers: Vec<Vec<usize>>,
    /// Physical cores in all, and fast ones in the chosen group.
    pub cores: usize,
    pub fast_cores: usize,
    pub threads: usize,
}

/// A sysfs CPU list ("0-3,8,10-11").
pub fn parse_list(s: &str) -> Vec<usize> {
    let mut v = Vec::new();
    for part in s.trim().split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        match part.split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.parse::<usize>(), b.parse::<usize>()) {
                    v.extend(a..=b);
                }
            }
            None => {
                if let Ok(a) = part.parse() {
                    v.push(a);
                }
            }
        }
    }
    v
}

fn read(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok()
}

impl Topo {
    /// This machine, limited to the CPUs the process may run on.
    pub fn read() -> Topo {
        Topo::read_from(Path::new("/sys/devices"), allowed().as_deref())
    }

    /// From a sysfs tree at `root` (`root/system/cpu/cpuN/...` and
    /// `root/cpu_core/cpus`); `allowed` limits the CPUs (None: all
    /// online ones).
    pub fn read_from(root: &Path, allowed: Option<&[usize]>) -> Topo {
        let cpu = root.join("system/cpu");
        let online = read(&cpu.join("online"))
            .map(|s| parse_list(&s))
            .unwrap_or_default();
        let mut ids: Vec<usize> = if online.is_empty() {
            (0..std::thread::available_parallelism().map_or(1, |n| n.get())).collect()
        } else {
            online
        };
        if let Some(a) = allowed {
            ids.retain(|i| a.contains(i));
        }
        let pcores = read(&root.join("cpu_core/cpus")).map(|s| parse_list(&s));
        let hybrid = pcores.as_ref().is_some_and(|p| !p.is_empty());
        let cpus = ids
            .iter()
            .map(|&id| {
                let d = cpu.join(format!("cpu{id}"));
                let first = |f: &str| {
                    read(&d.join(f))
                        .map(|s| parse_list(&s))
                        .and_then(|l| l.into_iter().min())
                };
                let core = first("topology/thread_siblings_list").unwrap_or(id);
                let l3 = first("cache/index3/shared_cpu_list").unwrap_or(0);
                let num = |f: &str| read(&d.join(f)).and_then(|s| s.trim().parse::<u64>().ok());
                let perf = match &pcores {
                    Some(p) if hybrid => {
                        if p.contains(&id) {
                            2
                        } else {
                            1
                        }
                    }
                    _ => num("acpi_cppc/highest_perf")
                        .or_else(|| num("cpufreq/cpuinfo_max_freq"))
                        .unwrap_or(1),
                };
                Cpu { id, core, l3, perf }
            })
            .collect();
        Topo { cpus, hybrid }
    }

    /// Physical cores among `cpus`.
    fn cores_of<'a>(cpus: impl Iterator<Item = &'a Cpu>) -> Vec<usize> {
        let mut c: Vec<usize> = cpus.map(|c| c.core).collect();
        c.sort_unstable();
        c.dedup();
        c
    }

    /// The placement: fast cores of one cache group; `workers` asks for
    /// that many (None: one per physical core of the group less one, at
    /// most 7). Asking for more than the group has takes cores outside
    /// it (the other fast ones first), never more workers than physical
    /// cores less one.
    pub fn plan(&self, workers: Option<usize>) -> Plan {
        let threads = self.cpus.len();
        let cores = Topo::cores_of(self.cpus.iter()).len();
        if self.cpus.is_empty() {
            return Plan {
                audio: Vec::new(),
                workers: Vec::new(),
                cores: 0,
                fast_cores: 0,
                threads: 0,
            };
        }
        let top = self.cpus.iter().map(|c| c.perf).max().unwrap_or(1).max(1);
        let fast = |c: &&Cpu| c.perf * 100 >= top * 85;
        // The cache group with the most fast physical cores (ties: the
        // group holding the fastest CPU, then the lowest id).
        let mut groups: Vec<usize> = self.cpus.iter().filter(fast).map(|c| c.l3).collect();
        groups.sort_unstable();
        groups.dedup();
        let best_perf = |g: usize| {
            self.cpus
                .iter()
                .filter(|c| c.l3 == g)
                .map(|c| c.perf)
                .max()
                .unwrap_or(0)
        };
        let group = groups
            .iter()
            .copied()
            .max_by_key(|&g| {
                let n = Topo::cores_of(self.cpus.iter().filter(fast).filter(|c| c.l3 == g)).len();
                (n, best_perf(g), usize::MAX - g)
            })
            .unwrap_or(0);
        let in_group: Vec<&Cpu> = self
            .cpus
            .iter()
            .filter(fast)
            .filter(|c| c.l3 == group)
            .collect();
        let group_cores = Topo::cores_of(in_group.iter().copied());
        let fast_cores = group_cores.len();
        // Cores in the order they are used: the group, then the other
        // fast cores, then the rest (fastest first).
        let mut order = group_cores.clone();
        let mut rest: Vec<&Cpu> = self
            .cpus
            .iter()
            .filter(|c| !order.contains(&c.core))
            .collect();
        rest.sort_by_key(|c| (std::cmp::Reverse(c.perf), c.core));
        for c in rest {
            if !order.contains(&c.core) {
                order.push(c.core);
            }
        }
        let auto = fast_cores.saturating_sub(1).min(7);
        let n = workers
            .unwrap_or(auto)
            .min(cores.saturating_sub(1))
            .min(super::pool::MAX_WORKERS);
        let siblings = |core: usize| -> Vec<usize> {
            self.cpus
                .iter()
                .filter(|c| c.core == core)
                .map(|c| c.id)
                .collect()
        };
        // The audio thread keeps the first core of the group; worker k
        // gets the next one.
        let workers = (0..n)
            .map(|k| siblings(order[(k + 1) % order.len()]))
            .collect();
        let audio = in_group.iter().map(|c| c.id).collect();
        Plan {
            audio,
            workers,
            cores,
            fast_cores,
            threads,
        }
    }
}

impl Plan {
    /// One line for the log and Settings, e.g. "6 cores / 12 threads,
    /// fast cores 6 (one cache), audio on 0,6, 5 workers".
    pub fn summary(&self) -> String {
        format!(
            "{} cores / {} threads, {} fast cores in one cache group, audio on cpus {}, {} workers",
            self.cores,
            self.threads,
            self.fast_cores,
            show_list(&audio_cpus(self, self.workers.len())),
            self.workers.len()
        )
    }
}

/// 1.16.2 quit fix: the CPUs the audio thread keeps to when the first
/// `n` workers of `plan` run: the group's, less every CPU of a core a
/// worker is pinned to (the whole group when that leaves none). A
/// worker is pinned to one core and runs one priority under the audio
/// thread: on a shared core the audio thread, waiting for that worker,
/// would keep it from running (NIRUDAW 1.16.1's hang at quit on studio).
pub fn audio_cpus(plan: &Plan, n: usize) -> Vec<usize> {
    let taken: Vec<usize> = plan.workers.iter().take(n).flatten().copied().collect();
    let own: Vec<usize> = plan
        .audio
        .iter()
        .copied()
        .filter(|c| !taken.contains(c))
        .collect();
    if own.is_empty() {
        plan.audio.clone()
    } else {
        own
    }
}

/// "0-3,8".
/// 1.17: whether an audio thread on [`audio_cpus`] shares no CPU with
/// the first `n` workers of `plan` (false when it had to take the whole
/// group, or without workers).
pub fn kept_apart(plan: &Plan, n: usize) -> bool {
    let own = audio_cpus(plan, n);
    n > 0
        && !plan.workers.is_empty()
        && plan
            .workers
            .iter()
            .take(n)
            .flatten()
            .all(|c| !own.contains(c))
}

pub fn show_list(ids: &[usize]) -> String {
    let mut v = ids.to_vec();
    v.sort_unstable();
    v.dedup();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let mut j = i;
        while j + 1 < v.len() && v[j + 1] == v[j] + 1 {
            j += 1;
        }
        out.push(if j > i {
            format!("{}-{}", v[i], v[j])
        } else {
            v[i].to_string()
        });
        i = j + 1;
    }
    out.join(",")
}

/// The CPUs this process may run on (None: unknown).
pub fn allowed() -> Option<Vec<usize>> {
    // SAFETY: a plain query of this process's mask into a local set.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        if libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) != 0 {
            return None;
        }
        Some(
            (0..libc::CPU_SETSIZE as usize)
                .filter(|&i| libc::CPU_ISSET(i, &set))
                .collect(),
        )
    }
}

/// 1.17: studio mode's shield (NIRUWM 0.60) gives desktop programs nice
/// 10 and keeps them off the audio core; it writes what it gives them to
/// `$XDG_RUNTIME_DIR/nirux-shield` (`nice=`, `desktop=` CPU list). NIRUDAW
/// started from a shielded program (a terminal, the launcher) inherited
/// both and would plan its threads on the desktop's CPUs only: it takes
/// the whole machine and a normal nice back, before any thread starts.
/// Called first in `main`; a no-op without the file.
pub fn leave_shield() {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return;
    };
    let Ok(text) = std::fs::read_to_string(Path::new(&dir).join("nirux-shield")) else {
        return;
    };
    let val = |k: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(k))
            .map(str::trim)
            .unwrap_or("")
    };
    let desktop = parse_list(val("desktop="));
    if !desktop.is_empty() && allowed().is_some_and(|a| a == desktop) {
        let online = std::fs::read_to_string("/sys/devices/system/cpu/online")
            .map(|s| parse_list(&s))
            .unwrap_or_default();
        if let Some(m) = Mask::new(&online) {
            m.apply();
        }
    }
    if let Ok(nice) = val("nice=").parse::<i32>() {
        // SAFETY: plain queries and a change of this process's priority.
        unsafe {
            *libc::__errno_location() = 0;
            let now = libc::getpriority(libc::PRIO_PROCESS, 0);
            if now == nice && nice > 0 && *libc::__errno_location() == 0 {
                libc::setpriority(libc::PRIO_PROCESS, 0, 0);
            }
        }
    }
}

/// Whether pinning is on (`NIRUDAW_PIN=0` turns it off).
pub fn pinning() -> bool {
    std::env::var("NIRUDAW_PIN").map_or(true, |v| v.trim() != "0")
}

/// A CPU set made off the audio thread, applied on it with `apply`.
#[derive(Clone, Copy)]
pub struct Mask(libc::cpu_set_t);

impl Mask {
    pub fn new(ids: &[usize]) -> Option<Mask> {
        if ids.is_empty() {
            return None;
        }
        // SAFETY: a zeroed set filled with valid indices.
        unsafe {
            let mut set: libc::cpu_set_t = std::mem::zeroed();
            for &i in ids {
                if i < libc::CPU_SETSIZE as usize {
                    libc::CPU_SET(i, &mut set);
                }
            }
            Some(Mask(set))
        }
    }

    /// Pin the calling thread (one system call, no allocation).
    pub fn apply(&self) -> bool {
        // SAFETY: sets this thread's own mask from a valid set.
        unsafe { libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &self.0) == 0 }
    }
}

/// This machine's plan for `workers` (None: automatic), read once.
pub fn machine() -> &'static Topo {
    static T: std::sync::OnceLock<Topo> = std::sync::OnceLock::new();
    T.get_or_init(Topo::read)
}

/// The audio thread's mask (made once, off the audio thread).
pub fn audio_mask() -> Option<Mask> {
    static M: std::sync::OnceLock<Option<Mask>> = std::sync::OnceLock::new();
    *M.get_or_init(|| {
        if !pinning() {
            return None;
        }
        let p = machine().plan(None);
        Mask::new(&audio_cpus(&p, p.workers.len()))
    })
}

/// Whether FTZ and DAZ are on for the calling thread (x86).
pub fn denormals_off() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        #[allow(deprecated)]
        // SAFETY: reads this thread's MXCSR.
        let csr = unsafe { std::arch::x86_64::_mm_getcsr() };
        csr & 0x8040 == 0x8040
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A fake sysfs: `cpus` as (id, siblings, l3 list, perf file, value).
    fn tree(
        name: &str,
        cpus: &[(usize, &str, &str)],
        perf: &str,
        vals: &[u64],
        pcores: Option<&str>,
    ) -> PathBuf {
        let root = std::env::temp_dir().join(format!("nirudaw-topo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cpu = root.join("system/cpu");
        std::fs::create_dir_all(&cpu).unwrap();
        let n = cpus.len();
        std::fs::write(cpu.join("online"), format!("0-{}\n", n - 1)).unwrap();
        for (k, (id, sib, l3)) in cpus.iter().enumerate() {
            let d = cpu.join(format!("cpu{id}"));
            std::fs::create_dir_all(d.join("topology")).unwrap();
            std::fs::create_dir_all(d.join("cache/index3")).unwrap();
            std::fs::write(d.join("topology/thread_siblings_list"), format!("{sib}\n")).unwrap();
            std::fs::write(d.join("cache/index3/shared_cpu_list"), format!("{l3}\n")).unwrap();
            if !perf.is_empty() {
                let f = d.join(perf);
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(f, format!("{}\n", vals[k])).unwrap();
            }
        }
        if let Some(p) = pcores {
            std::fs::create_dir_all(root.join("cpu_core")).unwrap();
            std::fs::write(root.join("cpu_core/cpus"), format!("{p}\n")).unwrap();
        }
        root
    }

    #[test]
    fn lists_parse_and_show() {
        assert_eq!(parse_list("0-3,8,10-11\n"), vec![0, 1, 2, 3, 8, 10, 11]);
        assert_eq!(show_list(&[0, 1, 2, 3, 8, 10, 11]), "0-3,8,10-11");
        assert!(parse_list("").is_empty());
    }

    /// othala: Xeon W-1250, 6 cores, 12 threads, siblings n and n+6.
    #[test]
    fn six_cores_twelve_threads_get_five_workers_one_per_core() {
        let cpus: Vec<(usize, String, &str)> = (0..12)
            .map(|i| (i, format!("{},{}", i % 6, i % 6 + 6), "0-11"))
            .collect();
        let c: Vec<(usize, &str, &str)> =
            cpus.iter().map(|(i, s, l)| (*i, s.as_str(), *l)).collect();
        let r = tree(
            "w1250",
            &c,
            "cpufreq/cpuinfo_max_freq",
            &[4_700_000; 12],
            None,
        );
        let t = Topo::read_from(&r, None);
        let p = t.plan(None);
        assert_eq!((p.cores, p.threads, p.fast_cores), (6, 12, 6));
        assert_eq!(p.workers.len(), 5);
        // Each worker on its own physical core, never the audio's first.
        let mut cores: Vec<usize> = p.workers.iter().map(|w| w[0] % 6).collect();
        cores.sort_unstable();
        assert_eq!(cores, vec![1, 2, 3, 4, 5]);
        assert_eq!(p.workers[0], vec![1, 7]);
        assert_eq!(p.audio.len(), 12);
        // 1.16.2: the audio thread keeps off the workers' cores.
        assert_eq!(audio_cpus(&p, 5), vec![0, 6]);
        assert_eq!(audio_cpus(&p, 2), vec![0, 3, 4, 5, 6, 9, 10, 11]);
        assert!(kept_apart(&p, 5) && kept_apart(&p, 2));
        assert!(p.summary().contains("audio on cpus 0,6, 5 workers"));
        let _ = std::fs::remove_dir_all(r);
    }

    /// studio: i5-8500, 6 cores without SMT. 1.16.1 let the audio thread
    /// run on all six while five workers were pinned to cores 1 to 5.
    #[test]
    fn studio_six_cores_keep_the_audio_thread_on_the_free_core() {
        let ids: Vec<(usize, String)> = (0..6).map(|i| (i, i.to_string())).collect();
        let c: Vec<(usize, &str, &str)> =
            ids.iter().map(|(i, s)| (*i, s.as_str(), "0-5")).collect();
        let r = tree(
            "i58500",
            &c,
            "cpufreq/cpuinfo_max_freq",
            &[4_100_000; 6],
            None,
        );
        let p = Topo::read_from(&r, None).plan(None);
        assert_eq!((p.cores, p.threads, p.fast_cores), (6, 6, 6));
        assert_eq!(p.workers.len(), 5);
        assert_eq!(p.audio, (0..6).collect::<Vec<_>>(), "the group");
        let own = audio_cpus(&p, p.workers.len());
        assert_eq!(own, vec![0]);
        for w in &p.workers {
            assert!(w.iter().all(|c| !own.contains(c)), "{w:?} {own:?}");
        }
        // Fewer workers started: the audio thread may use the rest.
        assert_eq!(audio_cpus(&p, 3), vec![0, 4, 5]);
        assert_eq!(audio_cpus(&p, 0), (0..6).collect::<Vec<_>>());
        // 1.17: kept apart from every worker (a stall cannot be an
        // inversion there); without workers there is nothing to keep.
        assert!(kept_apart(&p, p.workers.len()));
        assert!(kept_apart(&p, 3));
        assert!(!kept_apart(&p, 0));
        let _ = std::fs::remove_dir_all(r);
    }

    /// The X240: Haswell i5, 2 cores, 4 threads.
    #[test]
    fn a_haswell_with_two_cores_gets_one_worker() {
        let c = [
            (0, "0,2", "0-3"),
            (1, "1,3", "0-3"),
            (2, "0,2", "0-3"),
            (3, "1,3", "0-3"),
        ];
        let r = tree(
            "x240",
            &c,
            "cpufreq/cpuinfo_max_freq",
            &[2_900_000; 4],
            None,
        );
        let p = Topo::read_from(&r, None).plan(None);
        assert_eq!((p.cores, p.threads, p.fast_cores), (2, 4, 2));
        assert_eq!(p.workers, vec![vec![1, 3]]);
        // More asked for than cores: still one per core less one.
        assert_eq!(Topo::read_from(&r, None).plan(Some(3)).workers.len(), 1);
        let _ = std::fs::remove_dir_all(r);
    }

    /// Intel hybrid (Arrow Lake style: 8 P-cores without SMT, 16 E-cores
    /// in clusters of 4 sharing the L3 with everyone).
    #[test]
    fn intel_hybrid_uses_the_performance_cores() {
        let ids: Vec<(usize, String)> = (0..24).map(|i| (i, i.to_string())).collect();
        let c: Vec<(usize, &str, &str)> =
            ids.iter().map(|(i, s)| (*i, s.as_str(), "0-23")).collect();
        let r = tree(
            "arrow",
            &c,
            "cpufreq/cpuinfo_max_freq",
            &[5_000_000; 24],
            Some("0-7"),
        );
        let t = Topo::read_from(&r, None);
        assert!(t.hybrid);
        let p = t.plan(None);
        assert_eq!(p.fast_cores, 8);
        assert_eq!(p.audio, (0..8).collect::<Vec<_>>());
        assert_eq!(audio_cpus(&p, p.workers.len()), vec![0]);
        assert_eq!(p.workers.len(), 7);
        assert!(
            p.workers.iter().all(|w| w.iter().all(|&i| i < 8)),
            "{:?}",
            p.workers
        );
        let _ = std::fs::remove_dir_all(r);
    }

    /// AMD hybrid (Ryzen AI 9 HX 375 style): 4 Zen5 cores (CCX 0, ranked
    /// higher) and 8 Zen5c cores (CCX 1), SMT siblings n and n+12.
    #[test]
    fn zen5_hybrid_keeps_to_the_fast_ccx() {
        let mut c = Vec::new();
        let mut vals = Vec::new();
        let sib: Vec<String> = (0..24)
            .map(|i| format!("{},{}", i % 12, i % 12 + 12))
            .collect();
        for (i, s) in sib.iter().enumerate() {
            let core = i % 12;
            let l3 = if core < 4 { "0-3,12-15" } else { "4-11,16-23" };
            c.push((i, s.as_str(), l3));
            vals.push(if core < 4 { 196 } else { 120 + core as u64 });
        }
        let r = tree("zen5", &c, "acpi_cppc/highest_perf", &vals, None);
        let p = Topo::read_from(&r, None).plan(None);
        assert_eq!((p.cores, p.threads, p.fast_cores), (12, 24, 4));
        assert_eq!(p.workers.len(), 3);
        assert!(
            p.workers.iter().all(|w| w.iter().all(|&i| i % 12 < 4)),
            "{:?}",
            p.workers
        );
        assert_eq!(p.audio, vec![0, 1, 2, 3, 12, 13, 14, 15]);
        assert_eq!(audio_cpus(&p, 3), vec![0, 12]);
        // Asked for more: the slower cores come after the fast ones.
        let p = Topo::read_from(&r, None).plan(Some(6));
        assert_eq!(p.workers.len(), 6);
        assert!(p.workers[..3].iter().all(|w| w[0] % 12 < 4));
        assert!(p.workers[3..].iter().all(|w| w[0] % 12 >= 4));
        let _ = std::fs::remove_dir_all(r);
    }

    /// Two equal CCDs (a desktop Ryzen): one cache group is used.
    #[test]
    fn two_equal_ccds_keep_the_workers_in_one() {
        let sib: Vec<String> = (0..32)
            .map(|i| format!("{},{}", i % 16, i % 16 + 16))
            .collect();
        let c: Vec<(usize, &str, &str)> = (0..32)
            .map(|i| {
                (
                    i,
                    sib[i].as_str(),
                    if i % 16 < 8 {
                        "0-7,16-23"
                    } else {
                        "8-15,24-31"
                    },
                )
            })
            .collect();
        let r = tree("ccd", &c, "acpi_cppc/highest_perf", &[166; 32], None);
        let p = Topo::read_from(&r, None).plan(None);
        assert_eq!(p.fast_cores, 8);
        assert_eq!(p.workers.len(), 7);
        assert!(p.workers.iter().all(|w| w[0] % 16 < 8), "{:?}", p.workers);
        let _ = std::fs::remove_dir_all(r);
    }

    /// `taskset -c 0,6` on othala: one core with its sibling, no workers.
    #[test]
    fn taskset_limits_the_plan() {
        let cpus: Vec<(usize, String)> = (0..12)
            .map(|i| (i, format!("{},{}", i % 6, i % 6 + 6)))
            .collect();
        let c: Vec<(usize, &str, &str)> =
            cpus.iter().map(|(i, s)| (*i, s.as_str(), "0-11")).collect();
        let r = tree(
            "taskset",
            &c,
            "cpufreq/cpuinfo_max_freq",
            &[4_700_000; 12],
            None,
        );
        let p = Topo::read_from(&r, Some(&[0, 1, 6, 7])).plan(None);
        assert_eq!((p.cores, p.threads), (2, 4));
        assert_eq!(p.workers, vec![vec![1, 7]]);
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn the_real_machine_reads_and_masks_apply() {
        let t = Topo::read();
        assert!(!t.cpus.is_empty());
        let p = t.plan(None);
        assert!(p.workers.len() < p.cores.max(1));
        assert!(!p.summary().is_empty());
        let m = Mask::new(&allowed().unwrap()).unwrap();
        assert!(m.apply(), "pinning to the allowed set works");
    }
}

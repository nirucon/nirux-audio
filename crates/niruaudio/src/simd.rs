//! Which x86 vector instructions to use, chosen at run time
//! (NIRUX AUDIO 0.46, NIRUDAW 1.5.2).
//!
//! The release is built for the x86-64 baseline (SSE2), so it runs on any
//! 64-bit PC. A program may also ship a second build for x86-64-v3 (AVX2,
//! FMA, BMI1/2, F16C, LZCNT, MOVBE: Haswell 2013 and later, every Zen):
//! [`v3_sibling`] finds it next to the running program when this CPU can
//! run it, and NIRUDAW starts that one instead (see `crates/nirudaw`,
//! "Processor and threads" in docs/NIRUDAW-DESIGN.md).
//!
//! `NIRUAUDIO_SIMD=sse2` forces the baseline (also in tests, so the SSE2
//! path is always the one CI can check); `avx2` and `avx512` cap the
//! level the same way. Rust never fuses a multiply and an add on its own,
//! so a v3 build gives the same samples as the baseline: the golden
//! renders are bit-identical either way.

/// The vector level, lowest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The x86-64 baseline (or any other processor).
    Sse2,
    /// x86-64-v3: AVX2 with FMA, BMI1/2, F16C, LZCNT and MOVBE.
    Avx2,
    /// x86-64-v4: AVX-512 F/BW/CD/DQ/VL on top of v3.
    Avx512,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Sse2 => "sse2",
            Level::Avx2 => "avx2",
            Level::Avx512 => "avx512",
        }
    }

    /// `NIRUAUDIO_SIMD` text ("sse2", "avx2", "avx512"; also "baseline",
    /// "v1", "v3", "v4", "off").
    pub fn parse(s: &str) -> Option<Level> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sse2" | "sse" | "baseline" | "v1" | "v2" | "off" | "0" => Some(Level::Sse2),
            "avx2" | "avx" | "v3" => Some(Level::Avx2),
            "avx512" | "avx-512" | "v4" => Some(Level::Avx512),
            _ => None,
        }
    }
}

/// What this processor can run.
pub fn detected() -> Level {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::is_x86_feature_detected as has;
        let v3 = has!("avx2")
            && has!("fma")
            && has!("bmi1")
            && has!("bmi2")
            && has!("f16c")
            && has!("lzcnt")
            && has!("movbe");
        if !v3 {
            return Level::Sse2;
        }
        let v4 = has!("avx512f")
            && has!("avx512bw")
            && has!("avx512cd")
            && has!("avx512dq")
            && has!("avx512vl");
        if v4 {
            Level::Avx512
        } else {
            Level::Avx2
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    Level::Sse2
}

/// The level to use: what the processor can run, capped by
/// `NIRUAUDIO_SIMD` (read once).
pub fn level() -> Level {
    static L: std::sync::OnceLock<Level> = std::sync::OnceLock::new();
    *L.get_or_init(|| cap(detected(), std::env::var("NIRUAUDIO_SIMD").ok().as_deref()))
}

/// `found`, capped by an `NIRUAUDIO_SIMD` value (never raised above it).
pub fn cap(found: Level, env: Option<&str>) -> Level {
    match env.and_then(Level::parse) {
        Some(l) => l.min(found),
        None => found,
    }
}

/// The level this build was compiled for (the vector instructions the
/// compiler may use anywhere in it).
pub const fn compiled() -> Level {
    if cfg!(all(
        target_feature = "avx512f",
        target_feature = "avx512bw",
        target_feature = "avx512vl"
    )) {
        Level::Avx512
    } else if cfg!(all(target_feature = "avx2", target_feature = "fma")) {
        Level::Avx2
    } else {
        Level::Sse2
    }
}

/// The x86-64-v3 build of `exe` (`exe` + "-v3" in the same folder) when
/// this is the baseline build, the level allows AVX2 and the file is
/// there; None otherwise.
pub fn v3_sibling(exe: &std::path::Path) -> Option<std::path::PathBuf> {
    pick_v3(exe, compiled(), level(), |p| p.is_file())
}

/// [`v3_sibling`] with its inputs given (tests).
pub fn pick_v3(
    exe: &std::path::Path,
    compiled: Level,
    level: Level,
    exists: impl Fn(&std::path::Path) -> bool,
) -> Option<std::path::PathBuf> {
    if compiled >= Level::Avx2 || level < Level::Avx2 {
        return None;
    }
    let name = exe.file_name()?.to_str()?;
    if name.ends_with("-v3") {
        return None;
    }
    let v3 = exe.with_file_name(format!("{name}-v3"));
    exists(&v3).then_some(v3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn the_env_caps_never_raises() {
        assert_eq!(cap(Level::Avx2, Some("sse2")), Level::Sse2);
        assert_eq!(cap(Level::Avx2, Some("avx512")), Level::Avx2);
        assert_eq!(cap(Level::Avx512, Some("v3")), Level::Avx2);
        assert_eq!(cap(Level::Sse2, Some("avx2")), Level::Sse2);
        assert_eq!(cap(Level::Avx2, Some("nonsense")), Level::Avx2);
        assert_eq!(cap(Level::Avx2, None), Level::Avx2);
    }

    #[test]
    fn the_v3_build_is_picked_only_when_it_can_run() {
        let exe = Path::new("/home/u/.local/bin/nirudaw");
        let yes = |_: &Path| true;
        let want = Some(PathBuf::from("/home/u/.local/bin/nirudaw-v3"));
        assert_eq!(pick_v3(exe, Level::Sse2, Level::Avx2, yes), want);
        assert_eq!(pick_v3(exe, Level::Sse2, Level::Avx512, yes), want);
        // The forced fallback, an old CPU, a missing file, already v3.
        assert_eq!(pick_v3(exe, Level::Sse2, Level::Sse2, yes), None);
        assert_eq!(pick_v3(exe, Level::Sse2, Level::Avx2, |_| false), None);
        assert_eq!(pick_v3(exe, Level::Avx2, Level::Avx2, yes), None);
        let v3 = Path::new("/home/u/.local/bin/nirudaw-v3");
        assert_eq!(pick_v3(v3, Level::Sse2, Level::Avx2, yes), None);
    }

    #[test]
    fn detection_runs_and_this_build_can_run_on_this_cpu() {
        assert!(detected() >= compiled());
        assert!(level() <= detected());
        for l in [Level::Sse2, Level::Avx2, Level::Avx512] {
            assert_eq!(Level::parse(l.name()), Some(l));
        }
    }
}

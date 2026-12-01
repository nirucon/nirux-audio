//! Shared set-up for the integration tests: the helper binary, a private
//! HOME, and the NIRUX AUDIO plugins as test subjects.
#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::sync::Once;

static INIT: Once = Once::new();

/// This run's own folder below the target directory
/// (`<profile>/niruhost-test/<pid>`); folders of finished runs are removed
/// at the start of the next one.
pub fn base() -> PathBuf {
    let helper = PathBuf::from(env!("CARGO_BIN_EXE_nirumasterlab-host"));
    let root = helper.parent().unwrap().join("niruhost-test");
    root.join(std::process::id().to_string())
}

pub fn scratch(tag: &str) -> PathBuf {
    let d = base().join(format!("{tag}-{}", niruhost::shm::mono_ns()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The helper from this build, and a temporary HOME for every plugin the
/// tests load (no settings of the user's are read or written).
pub fn init() {
    INIT.call_once(|| {
        let me = base();
        if let Ok(rd) = std::fs::read_dir(me.parent().unwrap()) {
            for e in rd.flatten() {
                let pid = e.file_name().to_string_lossy().into_owned();
                if pid.parse::<u32>().is_ok() && !Path::new("/proc").join(&pid).exists() {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        std::env::set_var("NIRUHOST_HELPER", env!("CARGO_BIN_EXE_nirumasterlab-host"));
        let home = me.join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
        std::env::set_var("XDG_DATA_HOME", home.join(".local/share"));
        std::env::set_var("XDG_CACHE_HOME", home.join(".cache"));
    });
}

pub fn link_or_copy(from: &Path, to: &Path) {
    if std::fs::hard_link(from, to).is_err() {
        std::fs::copy(from, to).unwrap();
    }
}

/// A folder with the test plugins as bundles (NAME.clap and
/// NAME.vst3/Contents/x86_64-linux/NAME.so, as `xtask bundle` lays them
/// out): `$NIRUHOST_TEST_PLUGINS`, or assembled (hard links) from the
/// libraries built in the target directory (`cargo build -p nirueq -p
/// nirutape`, and `-p nirucomp` for the latency test). None when there are
/// none (the tests then skip).
pub fn plugin_dir() -> Option<PathBuf> {
    init();
    if let Some(d) = std::env::var_os("NIRUHOST_TEST_PLUGINS").map(PathBuf::from) {
        if d.is_dir() {
            return Some(d);
        }
    }
    let helper = PathBuf::from(env!("CARGO_BIN_EXE_nirumasterlab-host"));
    let profile = helper.parent()?;
    let out = base().join("plugins");
    static ASSEMBLE: Once = Once::new();
    ASSEMBLE.call_once(|| {
        for slug in ["nirueq", "nirutape", "nirucomp"] {
            let lib = profile.join(format!("lib{slug}.so"));
            if !lib.exists() {
                continue;
            }
            let name = slug.to_uppercase();
            std::fs::create_dir_all(&out).unwrap();
            link_or_copy(&lib, &out.join(format!("{name}.clap")));
            let v = out.join(format!("{name}.vst3/Contents/x86_64-linux"));
            std::fs::create_dir_all(&v).unwrap();
            link_or_copy(&lib, &v.join(format!("{name}.so")));
        }
    });
    if out.is_dir() {
        Some(out)
    } else {
        eprintln!(
            "skip: no test plugins (set NIRUHOST_TEST_PLUGINS or run `cargo build -p nirueq -p nirutape`)"
        );
        None
    }
}

/// The scanned plugins of the test folder, by name.
pub fn plugins(dir: &Path) -> Vec<niruhost::PluginDesc> {
    static FOUND: std::sync::Mutex<Option<(PathBuf, Vec<niruhost::PluginDesc>)>> =
        std::sync::Mutex::new(None);
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((d, list)) = found.as_ref() {
        if d == dir {
            return list.clone();
        }
    }
    let cache = scratch("cache").join("cache.tsv");
    let res = niruhost::scan_paths(&[dir.to_path_buf()], &cache, true, &|_, _, _| {});
    assert!(res.blocked.is_empty(), "blocked: {:?}", res.blocked);
    *found = Some((dir.to_path_buf(), res.plugins.clone()));
    res.plugins
}

pub fn find(
    list: &[niruhost::PluginDesc],
    name: &str,
    f: niruhost::Format,
) -> Option<niruhost::PluginDesc> {
    list.iter()
        .find(|d| d.name == name && d.format == f)
        .cloned()
}

/// Two tones and a little noise (as the self test uses).
pub fn signal(n: usize) -> (Vec<f32>, Vec<f32>) {
    niruhost::host::selftest_signal(n, 48000.0)
}

//! Finding plugins: each file is loaded in a helper process with a timeout
//! and the results are cached.
//!
//! The cache is a small text file (default
//! `$XDG_CACHE_HOME/nirux-audio/nirumasterlab-plugins.tsv`), one record per
//! line, tab separated, with `\t`, `\n` and `\\` escaped:
//!
//! ```text
//! # niruhost plugin cache 1
//! F  <format> <path> <size> <mtime ns> ok
//! P  <id> <name> <vendor> <version> <gui 0|1>      (plugins of the F above)
//! F  <format> <path> <size> <mtime ns> blocked <reason>
//! ```
//!
//! A file is scanned again when its size or mtime changes (for a VST3
//! bundle: the Linux binary inside it). A blocked file (it crashed or hung
//! the scan helper, or could not be loaded) is only retried when it changes
//! or with `force`.
use crate::{Format, PluginDesc, ScanResult};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const HEADER: &str = "# niruhost plugin cache 1";

/// Where [`scan`] keeps its cache by default.
pub fn default_cache_path() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::home().map(|h| h.join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("nirux-audio").join("nirumasterlab-plugins.tsv")
}

/// The scan helper's time limit per file: `$NIRUHOST_SCAN_TIMEOUT`
/// seconds, 30 by default.
fn scan_timeout() -> Duration {
    std::env::var("NIRUHOST_SCAN_TIMEOUT")
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|s| *s > 0.0)
        .map(Duration::from_secs_f64)
        .unwrap_or(Duration::from_secs(30))
}

pub(crate) fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '\t' => o.push_str("\\t"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            c => o.push(c),
        }
    }
    o
}

pub(crate) fn unescape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.next() {
            Some('t') => o.push('\t'),
            Some('n') => o.push('\n'),
            Some('r') => o.push('\r'),
            Some(c) => o.push(c),
            None => {}
        }
    }
    o
}

/// The Linux binary of a VST3 bundle (or the file itself).
pub fn vst3_binary(path: &Path) -> PathBuf {
    if path.is_dir() {
        let arch = if cfg!(target_arch = "aarch64") {
            "aarch64-linux"
        } else if cfg!(target_arch = "x86") {
            "i386-linux"
        } else {
            "x86_64-linux"
        };
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dir = path.join("Contents").join(arch);
        let named = dir.join(format!("{stem}.so"));
        if named.exists() {
            return named;
        }
        // Some bundles name the binary differently: the only .so in there.
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "so") {
                    return p;
                }
            }
        }
        named
    } else {
        path.to_path_buf()
    }
}

/// Size and mtime (ns) of the file that identifies a plugin file.
fn identity(format: Format, path: &Path) -> Option<(u64, i128)> {
    let p = match format {
        Format::Clap => path.to_path_buf(),
        Format::Vst3 => vst3_binary(path),
    };
    let m = std::fs::metadata(p).ok()?;
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i128)
        .unwrap_or(0);
    Some((m.len(), mtime))
}

/// Every `.clap` file and `.vst3` bundle (or file) under the folders,
/// sorted and without duplicates. VST3 bundles are not descended into.
pub fn candidates(dirs: &[PathBuf]) -> Vec<(Format, PathBuf)> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<(Format, PathBuf)>) {
        if depth > 6 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            let ext = p
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if ext == "clap" && p.is_file() {
                out.push((Format::Clap, p));
            } else if ext == "vst3" && (p.is_dir() || p.is_file()) {
                out.push((Format::Vst3, p));
            } else if p.is_dir() {
                walk(&p, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for d in dirs {
        walk(d, 0, &mut out);
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|(_, p)| seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())));
    out
}

/// One file's cached result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub format: Format,
    pub path: PathBuf,
    pub size: u64,
    pub mtime: i128,
    pub result: Result<Vec<PluginDesc>, String>,
}

pub fn read_cache(path: &Path) -> Vec<Entry> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut lines = text.lines();
    if lines.next() != Some(HEADER) {
        return Vec::new();
    }
    let mut out: Vec<Entry> = Vec::new();
    for line in lines {
        let f: Vec<String> = line.split('\t').map(unescape).collect();
        match f.first().map(String::as_str) {
            Some("F") if f.len() >= 6 => {
                let (Some(format), Ok(size), Ok(mtime)) =
                    (Format::parse(&f[1]), f[3].parse(), f[4].parse())
                else {
                    continue;
                };
                let result = match f[5].as_str() {
                    "ok" => Ok(Vec::new()),
                    _ => Err(f.get(6).cloned().unwrap_or_default()),
                };
                out.push(Entry {
                    format,
                    path: PathBuf::from(&f[2]),
                    size,
                    mtime,
                    result,
                });
            }
            Some("P") if f.len() >= 6 => {
                if let Some(e) = out.last_mut() {
                    let (format, path) = (e.format, e.path.clone());
                    if let Ok(list) = &mut e.result {
                        list.push(PluginDesc {
                            format,
                            path,
                            id: f[1].clone(),
                            name: f[2].clone(),
                            vendor: f[3].clone(),
                            version: f[4].clone(),
                            has_gui: f[5] == "1",
                        });
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub fn write_cache(path: &Path, entries: &[Entry]) -> std::io::Result<()> {
    let mut s = String::new();
    s.push_str(HEADER);
    s.push('\n');
    for e in entries {
        let p = escape(&e.path.to_string_lossy());
        match &e.result {
            Ok(list) => {
                s.push_str(&format!(
                    "F\t{}\t{p}\t{}\t{}\tok\n",
                    e.format.as_str(),
                    e.size,
                    e.mtime
                ));
                for d in list {
                    s.push_str(&format!(
                        "P\t{}\t{}\t{}\t{}\t{}\n",
                        escape(&d.id),
                        escape(&d.name),
                        escape(&d.vendor),
                        escape(&d.version),
                        d.has_gui as u8
                    ));
                }
            }
            Err(why) => s.push_str(&format!(
                "F\t{}\t{p}\t{}\t{}\tblocked\t{}\n",
                e.format.as_str(),
                e.size,
                e.mtime,
                escape(why)
            )),
        }
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, s)?;
    std::fs::rename(&tmp, path)
}

/// Scan one file in a helper process. `Err` is the reason to block it.
pub fn scan_file(format: Format, path: &Path) -> Result<Vec<PluginDesc>, String> {
    scan_file_with(format, path, scan_timeout())
}

fn scan_file_with(
    format: Format,
    path: &Path,
    timeout: Duration,
) -> Result<Vec<PluginDesc>, String> {
    if format == Format::Vst3 && !vst3_binary(path).exists() {
        return Err("no Linux binary in the bundle".into());
    }
    let helper = crate::helper_path();
    let mut child = Command::new(&helper)
        .arg("--scan")
        .arg(format.as_str())
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", helper.display()))?;
    let mut stdout = child.stdout.take().expect("piped");
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(5)),
            _ => break None,
        }
    };
    let Some(status) = status else {
        let _ = child.kill();
        let _ = child.wait();
        // A plugin's own child may keep the pipe open: do not wait for it.
        drop(reader);
        return Err(format!("the scan hung (over {} s)", timeout.as_secs_f64()));
    };
    let out = reader.join().unwrap_or_default();
    use std::os::unix::process::ExitStatusExt;
    if let Some(sig) = status.signal() {
        return Err(format!("the plugin crashed the scan (signal {sig})"));
    }
    let mut list = Vec::new();
    let mut error = None;
    for line in out.lines() {
        let f: Vec<String> = line.split('\t').map(unescape).collect();
        match f.first().map(String::as_str) {
            Some("P") if f.len() >= 6 => list.push(PluginDesc {
                format,
                path: path.to_path_buf(),
                id: f[1].clone(),
                name: f[2].clone(),
                vendor: f[3].clone(),
                version: f[4].clone(),
                has_gui: f[5] == "1",
            }),
            Some("E") if f.len() >= 2 => error = Some(f[1].clone()),
            _ => {}
        }
    }
    match status.code() {
        Some(0) => Ok(list),
        Some(c) => Err(error.unwrap_or_else(|| format!("the scan failed (exit {c})"))),
        None => Err("the scan ended abnormally".into()),
    }
}

/// Scan the [`crate::search_paths`].
pub fn scan(cache: &Path, force: bool, progress: &dyn Fn(usize, usize, &Path)) -> ScanResult {
    scan_paths(&crate::search_paths(), cache, force, progress)
}

/// Scan the given folders. `progress(i, n, path)` is called before each
/// file (cached ones included). With `force` everything is scanned again.
pub fn scan_paths(
    dirs: &[PathBuf],
    cache: &Path,
    force: bool,
    progress: &dyn Fn(usize, usize, &Path),
) -> ScanResult {
    let files = candidates(dirs);
    let old: HashMap<PathBuf, Entry> = read_cache(cache)
        .into_iter()
        .map(|e| (e.path.clone(), e))
        .collect();
    let timeout = scan_timeout();
    let mut entries = Vec::with_capacity(files.len());
    for (i, (format, path)) in files.iter().enumerate() {
        progress(i, files.len(), path);
        let id = identity(*format, path).unwrap_or((0, 0));
        let cached = old
            .get(path)
            .filter(|e| !force && e.format == *format && (e.size, e.mtime) == id);
        let entry = match cached {
            Some(e) => e.clone(),
            None => Entry {
                format: *format,
                path: path.clone(),
                size: id.0,
                mtime: id.1,
                result: scan_file_with(*format, path, timeout),
            },
        };
        entries.push(entry);
    }
    // Keep records of folders not scanned this time (other search paths).
    let scanned: std::collections::HashSet<&PathBuf> = files.iter().map(|(_, p)| p).collect();
    let mut keep: Vec<Entry> = old
        .values()
        .filter(|e| !scanned.contains(&e.path) && !dirs.iter().any(|d| e.path.starts_with(d)))
        .cloned()
        .collect();
    keep.sort_by(|a, b| a.path.cmp(&b.path));
    let mut all = entries.clone();
    all.extend(keep);
    let _ = write_cache(cache, &all);
    let mut res = ScanResult::default();
    for e in entries {
        match e.result {
            Ok(list) => res.plugins.extend(list),
            Err(why) => res.blocked.push((e.path, why)),
        }
    }
    res.plugins.sort_by(|a, b| {
        (a.name.to_lowercase(), a.format.as_str()).cmp(&(b.name.to_lowercase(), b.format.as_str()))
    });
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "niruhost-scan-{tag}-{}-{}",
            std::process::id(),
            crate::shm::mono_ns()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn escaping_round_trips() {
        for s in ["", "plain", "a\tb", "line\nbreak", "back\\slash\\t", "é ü"] {
            assert_eq!(unescape(&escape(s)), s);
            assert!(!escape(s).contains('\t') && !escape(s).contains('\n'));
        }
    }

    #[test]
    fn cache_write_and_read() {
        let d = tmpdir("cache");
        let cache = d.join("sub/cache.tsv");
        let desc = |n: &str| PluginDesc {
            format: Format::Clap,
            path: PathBuf::from("/p/a\tb.clap"),
            id: format!("com.x.{n}"),
            name: format!("Name\n{n}"),
            vendor: "V\\".into(),
            version: "1.0".into(),
            has_gui: n == "one",
        };
        let entries = vec![
            Entry {
                format: Format::Clap,
                path: PathBuf::from("/p/a\tb.clap"),
                size: 123,
                mtime: 1_700_000_000_123_456_789,
                result: Ok(vec![desc("one"), desc("two")]),
            },
            Entry {
                format: Format::Vst3,
                path: PathBuf::from("/p/Bad.vst3"),
                size: 9,
                mtime: -5,
                result: Err("crashed\tbadly".into()),
            },
            Entry {
                format: Format::Clap,
                path: PathBuf::from("/p/empty.clap"),
                size: 1,
                mtime: 2,
                result: Ok(Vec::new()),
            },
        ];
        write_cache(&cache, &entries).unwrap();
        assert_eq!(read_cache(&cache), entries);
        std::fs::write(&cache, "something else\nF\tclap\t/x\t1\t2\tok\n").unwrap();
        assert!(read_cache(&cache).is_empty(), "a foreign file is ignored");
        assert!(read_cache(&d.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn candidates_find_clap_files_and_vst3_bundles() {
        let d = tmpdir("cand");
        std::fs::create_dir_all(d.join("vendor/deep")).unwrap();
        std::fs::write(d.join("A.clap"), b"x").unwrap();
        std::fs::write(d.join("vendor/deep/B.CLAP"), b"x").unwrap();
        std::fs::write(d.join("notes.txt"), b"x").unwrap();
        let bundle = d.join("C.vst3/Contents/x86_64-linux");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(bundle.join("C.so"), b"x").unwrap();
        // A .clap inside a VST3 bundle is not a separate plugin.
        std::fs::write(d.join("C.vst3/Contents/inner.clap"), b"x").unwrap();
        let c = candidates(&[d.clone(), d.clone()]);
        let names: Vec<(Format, String)> = c
            .iter()
            .map(|(f, p)| (*f, p.strip_prefix(&d).unwrap().display().to_string()))
            .collect();
        assert_eq!(
            names,
            vec![
                (Format::Clap, "A.clap".to_string()),
                (Format::Vst3, "C.vst3".to_string()),
                (Format::Clap, "vendor/deep/B.CLAP".to_string()),
            ]
        );
        if cfg!(target_arch = "x86_64") {
            assert_eq!(vst3_binary(&d.join("C.vst3")), bundle.join("C.so"));
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}

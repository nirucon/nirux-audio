//! STEM SPLIT (1.21): a finished recording (a demo, a rehearsal, an old
//! idea) split into VOCALS, DRUMS, BASS and OTHER (and PIANO with the
//! five-stem model), locally, on the CPU, on a worker thread of its own at
//! low priority.
//!
//! The model is Spleeter's (Deezer Research; code and trained models MIT,
//! <https://github.com/deezer/spleeter>), run by NIRUDAW's own code (no
//! Python, TensorFlow or other runtime). It is not in the repository:
//! it is fetched once, when asked for (the dialog or `nirudaw stems
//! install`), from Deezer's release on GitHub, its checksum checked, into
//! `<data>/nirudaw/models/<id>` (`$NIRUDAW_STEMS_DIR` instead when set);
//! everything after that is offline.
//!
//! The stems add up to the recording exactly: the last one (OTHER) is the
//! rest after the others (`split`).
pub mod ckpt;
pub mod cli;
pub mod gemm;
pub mod net;
pub mod sha256;
pub mod split;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// A model that can be fetched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Four,
    Five,
}

/// Where a model comes from and what it holds.
pub struct Spec {
    pub kind: Kind,
    pub id: &'static str,
    pub label: &'static str,
    pub url: &'static str,
    /// SHA-256 and size of the download.
    pub sha256: &'static str,
    pub bytes: u64,
    /// The files kept: name, SHA-256, size.
    pub files: [(&'static str, &'static str, u64); 2],
    /// The sources in the nets' order (the last is the rest).
    pub sources: &'static [&'static str],
    pub softmax: bool,
}

pub const MODELS: [Spec; 2] = [
    Spec {
        kind: Kind::Four,
        id: "spleeter-4stems",
        label: "4 STEMS",
        url: "https://github.com/deezer/spleeter/releases/download/v1.4.0/4stems.tar.gz",
        sha256: "3adb4a50ad4eb18c7c4d65fcf4cf2367a07d48408a5eb7d03cd20067429dfaa8",
        bytes: 146_308_147,
        files: [
            (
                "model.index",
                "99ea41b3ef9bfbc6a34520409427af5ba7a883173e57ea25d6c487584b891b18",
                10_368,
            ),
            (
                "model.data-00000-of-00001",
                "3823e0ef50835cca3907c386dc9667a6a9af77b40a20c3ab845a8d6c9592255d",
                157_228_152,
            ),
        ],
        sources: &["VOCALS", "DRUMS", "BASS", "OTHER"],
        softmax: false,
    },
    Spec {
        kind: Kind::Five,
        id: "spleeter-5stems",
        label: "5 STEMS",
        url: "https://github.com/deezer/spleeter/releases/download/v1.4.0/5stems.tar.gz",
        sha256: "25a1e87eb5f75cc72a4d2d5467a0a50ac75f05611f877c278793742513cc7218",
        bytes: 182_803_368,
        files: [
            (
                "model.index",
                "b20377789eb084cb5ac78d141a1d480dfdbf8c796ecc554a9b8e4376cd3cee20",
                12_941,
            ),
            (
                "model.data-00000-of-00001",
                "aace47a9eacc62e6fda823cee92ba45375b48e65b7c69713b91a7fa9d87ae920",
                196_535_188,
            ),
        ],
        sources: &["VOCALS", "PIANO", "DRUMS", "BASS", "OTHER"],
        softmax: true,
    },
];

impl Kind {
    pub fn spec(self) -> &'static Spec {
        match self {
            Kind::Four => &MODELS[0],
            Kind::Five => &MODELS[1],
        }
    }
}

/// The folder the models live in.
pub fn models_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("NIRUDAW_STEMS_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
        });
    data.join("nirudaw/models")
}

pub fn model_dir(k: Kind) -> PathBuf {
    models_dir().join(k.spec().id)
}

/// Whether the model's files are there (by their sizes; the checksums
/// were checked when it was fetched).
pub fn installed(k: Kind) -> bool {
    let d = model_dir(k);
    k.spec().files.iter().all(|(n, _, size)| {
        std::fs::metadata(d.join(n))
            .map(|m| m.len() == *size)
            .unwrap_or(false)
    })
}

/// Lower the calling thread's priority (nice 19): the split never
/// competes with the audio or the window.
pub fn lower_priority() {
    // SAFETY: plain syscalls on the calling thread.
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        libc::setpriority(libc::PRIO_PROCESS, tid, 19);
    }
}

pub mod worker {
    pub use super::lower_priority;
}

/// Threads a split uses: all cores but one, at most 8 (niced).
pub fn default_threads() -> u32 {
    let n = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    n.saturating_sub(1).clamp(1, 8) as u32
}

/// Fetch model `k` (download, checksum, unpack, check the files). Calls
/// `progress` with the bytes so far; `cancel` stops it.
pub fn install(
    k: Kind,
    progress: &dyn Fn(u64),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    let spec = k.spec();
    let root = models_dir();
    std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    // A new empty folder for the download.
    let tmp = root.join(format!(".fetch-{}-{}", spec.id, std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let r = fetch_into(spec, &tmp, progress, cancel);
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    r
}

fn fetch_into(
    spec: &Spec,
    tmp: &Path,
    progress: &dyn Fn(u64),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    let archive = tmp.join("model.tar.gz");
    let mut child = std::process::Command::new("curl")
        .args(["-fsSL", "--retry", "2", "--connect-timeout", "20", "-o"])
        .arg(&archive)
        .arg(spec.url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl: {e} (is curl installed?)"))?;
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cancelled".into());
        }
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        progress(std::fs::metadata(&archive).map(|m| m.len()).unwrap_or(0));
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut e, &mut err);
        }
        return Err(format!("the download failed: {}", err.trim()));
    }
    progress(spec.bytes);
    let got = sha256::file(&archive)?;
    if got != spec.sha256 {
        return Err(format!("the download's checksum is wrong ({got})"));
    }
    let x = tmp.join("x");
    std::fs::create_dir(&x).map_err(|e| e.to_string())?;
    // Only the two files, by name (nothing else in the archive is written).
    let out = std::process::Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(&x)
        .args(["--no-same-owner", "--no-same-permissions"])
        .args(spec.files.iter().map(|f| f.0))
        .output()
        .map_err(|e| format!("tar: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "unpacking failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    for (name, sum, size) in &spec.files {
        let p = x.join(name);
        let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        if len != *size || sha256::file(&p)? != *sum {
            return Err(format!("{name}: not the expected file"));
        }
    }
    std::fs::write(x.join("SOURCE.txt"), source_note(spec)).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&archive);
    let dest = tmp.parent().unwrap_or(tmp).join(spec.id);
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::rename(&x, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let _ = std::fs::remove_dir_all(tmp);
    Ok(())
}

fn source_note(spec: &Spec) -> String {
    format!(
        "{} for NIRUDAW STEM SPLIT\n\
         Source: {}\nSHA-256 of the download: {}\n\
         Spleeter by Deezer Research, code and trained models under the MIT\n\
         License (Copyright (c) 2019-present, Deezer SA), see\n\
         https://github.com/deezer/spleeter and the JOSS paper\n\
         https://joss.theoj.org/papers/10.21105/joss.02154\n",
        spec.id, spec.url, spec.sha256
    )
}

/// Remove model `k`.
pub fn remove(k: Kind) -> Result<(), String> {
    let d = model_dir(k);
    if d.exists() {
        std::fs::remove_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    Ok(())
}

/// Load model `k` from its folder.
pub fn load(k: Kind) -> Result<split::Model, String> {
    load_from(k, &model_dir(k))
}

pub fn load_from(k: Kind, dir: &Path) -> Result<split::Model, String> {
    let spec = k.spec();
    let ck = ckpt::Ckpt::open(dir)?;
    let mut nets: Vec<Box<dyn split::Net>> = Vec::new();
    for j in 0..spec.sources.len() {
        nets.push(Box::new(net::UNet::load(&ck, j)?));
    }
    Ok(split::Model {
        sources: spec.sources.to_vec(),
        softmax: spec.softmax,
        nets,
    })
}

/// About how much memory a split of `frames` frames of `channels`
/// channels at `rate` takes (bytes): the audio at both rates, the stems,
/// the model and one piece's work.
pub fn memory_need(k: Kind, frames: u64, rate: u32, channels: usize) -> u64 {
    let s = k.spec().sources.len() as u64;
    let n44 = frames * split::RATE as u64 / rate.max(1) as u64;
    let native = frames * channels as u64 * 4;
    let at44 = n44 * 2 * 4;
    let model = k.spec().files[1].2;
    native * (s + 1) + at44 * s + model + 200_000_000
}

/// Memory free for the split (MemAvailable), if it can be read.
pub fn memory_free() -> Option<u64> {
    let m = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = m.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// Seconds a split takes per second of audio on one thread (measured
/// on urdr, an i7-11700K with AVX2: 240 s of audio in 58 to 64 s).
pub const SECONDS_PER_SECOND: f64 = 0.27;

/// About how long a split of `secs` seconds takes with `threads` (more
/// threads help less than in proportion, and a busy computer comes
/// first: the split runs at the lowest priority).
pub fn time_guess(secs: f64, threads: u32) -> f64 {
    secs * SECONDS_PER_SECOND / (threads.max(1) as f64).powf(0.6)
}

/// What to split: frames `from..to` of media file `file` (relative to
/// project folder `dir`).
#[derive(Clone, Debug, PartialEq)]
pub struct Req {
    pub dir: PathBuf,
    pub file: String,
    pub from: u64,
    pub to: u64,
    pub kind: Kind,
    /// The stems' file names start with it.
    pub name: String,
}

/// A stem written: its source name and its media file (relative).
#[derive(Clone, Debug, PartialEq)]
pub struct Stem {
    pub source: &'static str,
    pub file: String,
    pub frames: u64,
}

/// Read, split and write the stems of `r` (None: cancelled). Runs on the
/// caller's thread (the worker).
pub fn run(r: &Req, ctl: &split::Control) -> Result<Option<Vec<Stem>>, String> {
    let model = load(r.kind)?;
    run_with(r, &model, ctl)
}

pub fn run_with(
    r: &Req,
    model: &split::Model,
    ctl: &split::Control,
) -> Result<Option<Vec<Stem>>, String> {
    let m = crate::engine::media::Media::open(&r.dir.join(&r.file))?;
    let (a, b) = (r.from.min(m.frames), r.to.min(m.frames));
    if b <= a {
        return Err("nothing to split".into());
    }
    let ch = m.channels.clamp(1, 2);
    let chans: Vec<Vec<f32>> = (0..ch)
        .map(|c| {
            (a..b)
                .map(|f| {
                    let v = m.sample(f, c);
                    if v.is_finite() {
                        v
                    } else {
                        0.0
                    }
                })
                .collect()
        })
        .collect();
    let rate = m.rate;
    drop(m);
    let Some(stems) = split::separate(model, &chans, rate, ctl)? else {
        return Ok(None);
    };
    drop(chans);
    let media = r.dir.join("media");
    std::fs::create_dir_all(&media).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (src, st) in model.sources.iter().zip(&stems) {
        if ctl.cancel.load(Ordering::Relaxed) {
            for s in &out {
                let s: &Stem = s;
                let _ = std::fs::remove_file(r.dir.join(&s.file));
            }
            return Ok(None);
        }
        let name = unique(
            &media,
            &format!("{}-{}", file_word(&r.name), src.to_lowercase()),
        );
        let refs: Vec<&[f32]> = st.iter().map(|c| c.as_slice()).collect();
        crate::engine::media::write_wav_f32(&media.join(&name), rate, &refs)?;
        out.push(Stem {
            source: src,
            file: format!("media/{name}"),
            frames: b - a,
        });
    }
    Ok(Some(out))
}

/// A name fit for a file: letters, digits and dashes.
fn file_word(s: &str) -> String {
    let w: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let w = w.trim_matches('-').chars().take(40).collect::<String>();
    if w.is_empty() {
        "stem".into()
    } else {
        w
    }
}

fn unique(dir: &Path, stem: &str) -> String {
    let mut name = format!("{stem}.wav");
    let mut k = 2;
    while dir.join(&name).exists() {
        name = format!("{stem}-{k}.wav");
        k += 1;
    }
    name
}

//! Loaded captures, shared by every NIRURACK in the process, and their
//! level calibration.
//!
//! A capture file is read and parsed once per process however many slots
//! and instances play it (NIRUDAW hosts many): the parsed model and its
//! calibration sit behind an `Arc`, each slot builds its own playing state
//! (`AmpEngine`) from it. Nothing here runs on the audio thread.
//!
//! Calibration: the first time a capture is seen, a fixed signal (pink
//! noise at -18 dBFS RMS, two seconds, the same samples every time) is
//! played through it at the model's own rate, both sides K-weighted, and
//! the difference is the gain that brings the capture back to the level
//! it was given. It is kept in `~/.cache/nirux-audio/nirurack/calib/`
//! under a hash of the file, so it is measured once per machine.
use niruaudio::dsp::{Biquad, Noise, Shape};
use niruaudio::engines::nam::model::{self as nam, NamFile};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

/// Bump when the calibration changes: old cache files are not read.
pub const CALIB_VERSION: u32 = 1;
/// The calibration signal's level (dBFS RMS).
pub const CALIB_LEVEL_DB: f32 = -18.0;
/// The signal's length and the part measured (seconds).
const CALIB_SECS: f32 = 2.0;
const CALIB_SKIP: f32 = 0.5;
/// The most a calibration moves a capture's level.
pub const CALIB_LIMIT_DB: f32 = 30.0;

/// A capture ready to be played anywhere in the process.
pub struct ModelData {
    pub path: PathBuf,
    pub file: NamFile,
    /// FNV-1a of the file's bytes.
    pub hash: u64,
    /// The gain (dB) that brings the calibration signal out at its own
    /// K-weighted level.
    pub calib_db: f32,
    /// The output of the calibration signal before that gain: its
    /// K-weighted level and its sample peak (dBFS).
    pub out_db: f32,
    pub peak_db: f32,
    /// Whether the calibration came from the cache.
    pub cached: bool,
    /// The file's stated analog level at 0 dBFS in (`input_level_dbu`).
    pub stated_dbu: Option<f32>,
}

static MODELS: Mutex<Vec<(PathBuf, Weak<ModelData>)>> = Mutex::new(Vec::new());

/// The capture files read in this process that are still in use.
pub fn live() -> usize {
    let mut m = MODELS.lock().unwrap_or_else(|e| e.into_inner());
    m.retain(|(_, w)| w.strong_count() > 0);
    m.len()
}

/// How many times a file was read and parsed (tests).
pub static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    if path == crate::catalog::wire_path() {
        return Ok(crate::wire::FILE.as_bytes().to_vec());
    }
    std::fs::read(path).map_err(|_| format!("cannot read {}", file_name(path)))
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The capture at `path`, read once per process: the same `Arc` for every
/// slot that plays it while one does.
pub fn load(path: &Path) -> Result<Arc<ModelData>, String> {
    {
        let mut m = MODELS.lock().unwrap_or_else(|e| e.into_inner());
        m.retain(|(_, w)| w.strong_count() > 0);
        if let Some(d) = m
            .iter()
            .find(|(p, _)| p == path)
            .and_then(|(_, w)| w.upgrade())
        {
            return Ok(d);
        }
    }
    // Read and calibrate outside the lock (another slot may wait for a
    // different file meanwhile; the same file twice at once is read twice
    // and the first one in wins).
    let bytes = read_bytes(path)?;
    READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let text = String::from_utf8(bytes).map_err(|_| "not a model file".to_string())?;
    let file = nam::parse_file(&text)?;
    let hash = fnv(text.as_bytes());
    let (calib, cached) = match read_cache(hash) {
        Some(c) => (c, true),
        None => {
            let c = calibrate(&file)?;
            write_cache(hash, &c);
            (c, false)
        }
    };
    let data = Arc::new(ModelData {
        path: path.to_path_buf(),
        stated_dbu: file.input_level_dbu.map(|v| v as f32),
        file,
        hash,
        calib_db: calib.calib_db,
        out_db: calib.out_db,
        peak_db: calib.peak_db,
        cached,
    });
    let mut m = MODELS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(d) = m
        .iter()
        .find(|(p, _)| p == path)
        .and_then(|(_, w)| w.upgrade())
    {
        return Ok(d);
    }
    m.push((path.to_path_buf(), Arc::downgrade(&data)));
    Ok(data)
}

/// A calibration's numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calib {
    pub calib_db: f32,
    pub out_db: f32,
    pub peak_db: f32,
}

/// The calibration signal at `rate`: pink noise (Paul Kellet's filter on
/// a fixed white noise) scaled to -18 dBFS RMS, the same every time.
pub fn calib_signal(rate: f32) -> Vec<f32> {
    let n = (CALIB_SECS * rate) as usize;
    let mut w = Noise::new(0x5eed_1e55);
    let mut b = [0.0f32; 7];
    let mut x: Vec<f32> = (0..n)
        .map(|_| {
            let white = w.next();
            b[0] = 0.99886 * b[0] + white * 0.0555179;
            b[1] = 0.99332 * b[1] + white * 0.0750759;
            b[2] = 0.96900 * b[2] + white * 0.153852;
            b[3] = 0.86650 * b[3] + white * 0.3104856;
            b[4] = 0.55000 * b[4] + white * 0.5329522;
            b[5] = -0.7616 * b[5] - white * 0.0168980;
            let p = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + white * 0.5362;
            b[6] = white * 0.115926;
            p
        })
        .collect();
    let rms = (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / n.max(1) as f64).sqrt();
    let g = (niruaudio::dsp::db_to_gain(CALIB_LEVEL_DB) as f64 / rms.max(1e-12)) as f32;
    for v in &mut x {
        *v *= g;
    }
    x
}

/// K-weighted level (dB) of `x` at `rate` from sample `skip` on.
pub fn k_level(x: &[f32], rate: f32, skip: usize) -> f32 {
    let mut hp = Biquad::default();
    hp.design(Shape::HighPass, rate, 38.0, 0.5, 0.0);
    let mut sh = Biquad::default();
    sh.design(Shape::HighShelf, rate, 1681.0, 0.707, 4.0);
    let mut acc = 0.0f64;
    let mut n = 0usize;
    for (i, v) in x.iter().enumerate() {
        let y = sh.tick(hp.tick(*v));
        if i >= skip {
            acc += (y as f64) * (y as f64);
            n += 1;
        }
    }
    (10.0 * (acc / n.max(1) as f64).max(1e-30).log10()) as f32
}

/// Measure a capture (on a loader thread: a second or two of model time).
pub fn calibrate(file: &NamFile) -> Result<Calib, String> {
    let rate = file.sample_rate as f32;
    let x = calib_signal(rate);
    let mut net = file.build()?;
    // The portable kernels: the same numbers on every processor.
    net.set_fma(false);
    net.reset();
    let mut y = vec![0.0f32; x.len()];
    for (a, b) in x.chunks(256).zip(y.chunks_mut(256)) {
        net.process(a, b);
    }
    // The capture's DC does not count (the slot blocks it too).
    let mut dc = crate::engine::DcBlock::new(rate);
    dc.run(&mut y);
    if y.iter().any(|v| !v.is_finite()) {
        return Err("the capture gives no numbers".into());
    }
    let skip = (CALIB_SKIP * rate) as usize;
    let lin = k_level(&x, rate, skip);
    let out = k_level(&y, rate, skip);
    let peak = y[skip..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let peak_db = 20.0 * peak.max(1e-15).log10();
    if out < -120.0 {
        return Ok(Calib {
            calib_db: 0.0,
            out_db: out,
            peak_db,
        });
    }
    Ok(Calib {
        calib_db: (lin - out).clamp(-CALIB_LIMIT_DB, CALIB_LIMIT_DB),
        out_db: out,
        peak_db,
    })
}

fn cache_dir() -> Option<PathBuf> {
    niruaudio::packs::cache_root().map(|c| c.join("nirurack").join("calib"))
}

fn cache_file(hash: u64) -> Option<PathBuf> {
    cache_dir().map(|d| d.join(format!("{hash:016x}.v{CALIB_VERSION}")))
}

fn read_cache(hash: u64) -> Option<Calib> {
    let t = std::fs::read_to_string(cache_file(hash)?).ok()?;
    let mut it = t.split_whitespace().map(|v| v.parse::<f32>().ok());
    let c = Calib {
        calib_db: it.next()??,
        out_db: it.next()??,
        peak_db: it.next()??,
    };
    (c.calib_db.is_finite() && c.calib_db.abs() <= CALIB_LIMIT_DB).then_some(c)
}

fn write_cache(hash: u64, c: &Calib) {
    let (Some(dir), Some(file)) = (cache_dir(), cache_file(hash)) else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let tmp = dir.join(format!(".{hash:016x}.{}", std::process::id()));
    let text = format!("{} {} {}\n", c.calib_db, c.out_db, c.peak_db);
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
}

/// Every calibration of this process by file (tests and the check tool).
pub fn calibration_of(path: &Path) -> Option<(f32, bool)> {
    let m = MODELS.lock().unwrap_or_else(|e| e.into_inner());
    m.iter()
        .find(|(p, _)| p == path)
        .and_then(|(_, w)| w.upgrade())
        .map(|d| (d.calib_db, d.cached))
}

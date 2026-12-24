//! The style profile (1.6.0): what the user's own finished songs measure,
//! so ASSIST pulls toward the user's sound and not a generic pop balance.
//!
//! Built here, from the newest export of every project (`PROJECT/export/`
//! WAV or FLAC files) or from files the user names; kept in
//! `$NIRUDAW_CONFIG/assist/style.json`; sent as numbers only (no names,
//! no file paths, no audio).
use super::measure::{self, BANDS};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StyleProfile {
    /// How many songs it was made from.
    pub songs: u32,
    /// Mean and spread (standard deviation) of the songs' loudness.
    pub lufs: f32,
    pub lufs_spread: f32,
    pub true_peak: f32,
    pub crest: f32,
    pub lra: f32,
    pub correlation: f32,
    pub low_side_db: f32,
    /// The mean eight-band balance relative to each song's mid band
    /// (400 Hz to 1 kHz reads 0 dB), so loud and quiet songs compare.
    pub balance: Vec<f32>,
    /// Seconds since the epoch.
    pub built: u64,
}

pub fn path() -> PathBuf {
    super::dir().join("style.json")
}

pub fn load() -> Option<StyleProfile> {
    let t = std::fs::read_to_string(path()).ok()?;
    serde_json::from_str(&t).ok()
}

pub fn save(p: &StyleProfile) -> Result<(), String> {
    let t = serde_json::to_vec_pretty(p).map_err(|e| e.to_string())?;
    let f = path();
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    crate::devices::write_atomic(&f, &t)
}

fn audio_file(p: &Path) -> bool {
    p.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| matches!(x.to_ascii_lowercase().as_str(), "wav" | "flac"))
}

/// The newest mix export of every project under `music` (stems and
/// region exports are left out).
pub fn finished_songs(music: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(music) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for d in dirs {
        let Ok(ex) = std::fs::read_dir(d.join("export")) else {
            continue;
        };
        let newest = ex
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && audio_file(p))
            .filter(|p| {
                let n = p.file_name().map(|n| n.to_string_lossy().into_owned());
                n.is_some_and(|n| !n.contains("-region-") && !n.contains("-stems-"))
            })
            .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
            .max_by_key(|(t, _)| *t);
        if let Some((_, p)) = newest {
            out.push(p);
        }
    }
    out
}

fn mean(v: &[f32]) -> f32 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f32>() / v.len() as f32
    }
}

fn r1(x: f32) -> f32 {
    (x * 10.0).round() / 10.0
}

/// The profile of these songs (files that cannot be read are skipped);
/// None when none could be read.
pub fn build(files: &[PathBuf]) -> Option<StyleProfile> {
    let mut all: Vec<measure::Stats> = Vec::new();
    for f in files {
        let Ok((chans, rate)) = niruaudio::audiofile::decode(f) else {
            continue;
        };
        let Some(l) = chans.first() else { continue };
        let r = chans.get(1).unwrap_or(l);
        let s = measure::stats(l, r, rate);
        if !s.silent() {
            all.push(s);
        }
    }
    if all.is_empty() {
        return None;
    }
    let col = |f: &dyn Fn(&measure::Stats) -> f32| all.iter().map(f).collect::<Vec<f32>>();
    let lufs = col(&|s| s.lufs);
    let m = mean(&lufs);
    let spread = (lufs.iter().map(|x| (x - m).powi(2)).sum::<f32>() / lufs.len() as f32).sqrt();
    let mid = 3; // 400 Hz to 1 kHz
    let balance = (0..BANDS.len())
        .map(|i| r1(mean(&col(&|s| s.bands[i] - s.bands[mid]))))
        .collect();
    Some(StyleProfile {
        songs: all.len() as u32,
        lufs: r1(m),
        lufs_spread: r1(spread),
        true_peak: r1(mean(&col(&|s| s.true_peak))),
        crest: r1(mean(&col(&|s| s.crest))),
        lra: r1(mean(&col(&|s| s.lra))),
        correlation: (mean(&col(&|s| s.correlation)) * 100.0).round() / 100.0,
        low_side_db: r1(mean(&col(&|s| s.low_side_db))),
        balance,
        built: crate::project::now_secs(),
    })
}

/// Build from the user's finished songs and keep it: the profile.
pub fn rebuild() -> Result<StyleProfile, String> {
    let files = finished_songs(&crate::project::music_dir());
    let p = build(&files).ok_or("no finished songs found (export a mix of a song first)")?;
    save(&p)?;
    Ok(p)
}

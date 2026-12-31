//! Any .mid file by role: its drum notes read as General MIDI (channel
//! 10 when the file has it, else every channel), so a groove from a
//! pack's demo MIDI or any drum MIDI lands on the right drums of the kit
//! in use (`super::to_notes`).
use super::{gm_slot, Hit};
use std::path::{Path, PathBuf};

/// A .mid file read as hits: from beat 0 of the file, and its length in
/// beats (to the bar after its last hit, 4/4).
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub hits: Vec<Hit>,
    pub beats: f64,
    /// Notes on keys with no drum (left out).
    pub unknown: usize,
}

/// The hits of a Standard MIDI File.
pub fn read(bytes: &[u8]) -> Result<Imported, String> {
    let smf = crate::smf::read(bytes)?;
    let drums_ch = smf.tracks.iter().any(|t| t.channels().contains(&9));
    let mut hits = Vec::new();
    let mut unknown = 0;
    for t in &smf.tracks {
        for (b, m) in &t.events {
            if m[0] & 0xf0 != 0x90 || m[2] == 0 {
                continue;
            }
            if drums_ch && m[0] & 15 != 9 {
                continue;
            }
            match gm_slot(m[1]) {
                Some(s) => hits.push(Hit {
                    at: *b,
                    len: 0.25,
                    slot: s,
                    vel: m[2].clamp(1, 127),
                }),
                None => unknown += 1,
            }
        }
    }
    if hits.is_empty() {
        return Err(if unknown > 0 {
            "the file has notes, but none on drum keys".into()
        } else {
            "the file has no notes".into()
        });
    }
    hits.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    let last = hits.iter().map(|h| h.at).fold(0.0f64, f64::max);
    let beats = ((last / 4.0).floor() + 1.0) * 4.0;
    Ok(Imported {
        hits,
        beats,
        unknown,
    })
}

/// A .mid file on disk.
pub fn read_file(p: &Path) -> Result<Imported, String> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    read(&b)
}

/// The .mid files to offer: the kit's pack (its `MIDI/` and `Demos/`
/// folders), the project folder and `~/Music/MIDI`, newest names
/// first within each, at most `max`.
pub fn offered(pack: Option<&Path>, project: &Path, max: usize) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(p) = pack {
        for sub in ["MIDI", "Demos", "Demo", "midi", "demos"] {
            dirs.push(p.join(sub));
        }
        dirs.push(p.to_path_buf());
    }
    dirs.push(project.to_path_buf());
    dirs.push(project.join("midi"));
    if let Some(h) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(h).join("Music/MIDI"));
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut v: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_file() && crate::smf::is_midi_file(p))
            .collect();
        v.sort();
        for p in v {
            if !out.contains(&p) && out.len() < max {
                out.push(p);
            }
        }
    }
    out
}

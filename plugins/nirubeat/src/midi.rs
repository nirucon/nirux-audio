//! Patterns as standard MIDI files, for dragging into the host. Written
//! from the editor thread (a click on EXPORT), never the audio thread.
//!
//! A file is format 0 at 960 ticks per quarter note on channel 10: a track
//! name, the tempo, 4/4, a marker at the start of every pattern, and the
//! voices on their General MIDI keys (`GM_NOTE`). The notes come from the
//! sequencer's own clock, so swing, flams, ratchets and chance steps (as
//! on the first pass) are the same as in playback; humanize is left out.
//! Accents are velocity 127, plain steps 104.
use crate::params::VOICES;
use crate::seq::{self, Clock, Groove, Hit, Lane, LaneClock};
use crate::GM_NOTE;
use niruaudio::shared::Shared;
use std::path::{Path, PathBuf};

pub const PPQ: u16 = 960;
/// Channel 10 (index 9), the drum channel.
const CHANNEL: u8 = 9;
/// The longest note (a sixteenth); shorter when the key comes again.
const NOTE_TICKS: u32 = PPQ as u32 / 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiNote {
    pub tick: u32,
    pub key: u8,
    pub velocity: u8,
}

/// What to export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// One pass of one pattern.
    Pattern(usize),
    /// Every pattern with steps, A to H, one pass each.
    All,
    /// The song chain once through.
    Song,
}

/// One pass of pattern `p` from tick `at`; returns its length in ticks.
pub fn pattern_notes(
    shared: &Shared,
    p: usize,
    swing: f64,
    bpm: f64,
    at: u32,
    out: &mut Vec<MidiNote>,
) -> u32 {
    let (len, res) = seq::header(shared, p);
    let ticks = (len as f64 * seq::RES_BEATS[res] * PPQ as f64).round() as u32;
    let mut lanes = [Lane::default(); VOICES];
    for (v, lane) in lanes.iter_mut().enumerate() {
        *lane = Lane::read(shared, p, v);
    }
    let g = Groove {
        pattern: p,
        len,
        res,
        swing,
        humanize: 0.0,
        bpm,
        steps: Some((0, len as i64)),
        salt: 0,
    };
    // A beat more than the pattern, for late swung or flammed last steps.
    let n = ticks as usize + PPQ as usize;
    let mut hits = vec![Hit::default(); len * VOICES * 3 + 8];
    let mut count = 0;
    Clock::new().lane_hits_in(0.0, n, 1.0 / PPQ as f64, &g, &lanes, &mut hits, &mut count);
    for h in &hits[..count] {
        out.push(MidiNote {
            tick: at + h.offset as u32,
            key: GM_NOTE[h.voice],
            velocity: (h.velocity * 127.0).round().clamp(1.0, 127.0) as u8,
        });
    }
    ticks
}

/// Whether pattern `p` has any step on.
pub fn has_steps(shared: &Shared, p: usize) -> bool {
    (0..VOICES).any(|v| Lane::read(shared, p, v).0[0] != 0)
}

/// The notes and markers of an export: (notes, markers as (tick, text)).
/// None when there is nothing to write.
#[allow(clippy::type_complexity)]
pub fn collect(
    shared: &Shared,
    what: What,
    swing: f64,
    bpm: f64,
) -> Option<(Vec<MidiNote>, Vec<(u32, String)>, u32)> {
    let list: Vec<usize> = match what {
        What::Pattern(p) => vec![p % seq::PATTERN_COUNT],
        What::All => (0..seq::PATTERN_COUNT)
            .filter(|&p| has_steps(shared, p))
            .collect(),
        What::Song => (0..seq::song_len(shared))
            .map(|i| seq::song_entry(shared, i))
            .collect(),
    };
    if list.is_empty() {
        return None;
    }
    let mut notes = Vec::new();
    let mut markers = Vec::new();
    let mut at = 0u32;
    for (i, &p) in list.iter().enumerate() {
        let name = (b'A' + p as u8) as char;
        markers.push((
            at,
            if what == What::Song {
                format!("{} {name}", i + 1)
            } else {
                format!("Pattern {name}")
            },
        ));
        at += pattern_notes(shared, p, swing, bpm, at, &mut notes);
    }
    Some((notes, markers, at))
}

fn vlq(out: &mut Vec<u8>, mut v: u32) {
    let mut buf = [0u8; 5];
    let mut n = 0;
    loop {
        buf[n] = (v & 0x7f) as u8;
        n += 1;
        v >>= 7;
        if v == 0 {
            break;
        }
    }
    for k in (0..n).rev() {
        out.push(buf[k] | if k > 0 { 0x80 } else { 0 });
    }
}

/// A standard MIDI file (format 0) of the notes.
pub fn smf(
    name: &str,
    bpm: f64,
    notes: &[MidiNote],
    markers: &[(u32, String)],
    end: u32,
) -> Vec<u8> {
    // Events: (tick, order, bytes); at one tick: meta, note offs, note ons.
    let mut ev: Vec<(u32, u8, Vec<u8>)> = Vec::new();
    let meta = |kind: u8, data: &[u8]| {
        let mut b = vec![0xff, kind];
        vlq(&mut b, data.len() as u32);
        b.extend_from_slice(data);
        b
    };
    ev.push((0, 0, meta(0x03, name.as_bytes())));
    let us = (60_000_000.0 / bpm.clamp(20.0, 999.0)).round() as u32;
    ev.push((0, 0, meta(0x51, &us.to_be_bytes()[1..])));
    ev.push((0, 0, meta(0x58, &[4, 2, 24, 8])));
    for (t, text) in markers {
        ev.push((*t, 0, meta(0x06, text.as_bytes())));
    }
    let mut sorted = notes.to_vec();
    sorted.sort_by_key(|n| (n.tick, n.key));
    sorted.dedup_by_key(|n| (n.tick, n.key));
    for (i, n) in sorted.iter().enumerate() {
        let next = sorted[i + 1..]
            .iter()
            .find(|m| m.key == n.key)
            .map(|m| m.tick);
        let len = next
            .map(|t| (t - n.tick).min(NOTE_TICKS))
            .unwrap_or(NOTE_TICKS)
            .max(1);
        ev.push((n.tick, 2, vec![0x90 | CHANNEL, n.key, n.velocity]));
        ev.push((n.tick + len, 1, vec![0x80 | CHANNEL, n.key, 0]));
    }
    ev.sort_by_key(|e| (e.0, e.1));
    let last = ev.iter().map(|e| e.0).max().unwrap_or(0).max(end);
    let mut track = Vec::new();
    let mut now = 0;
    for (t, _, bytes) in &ev {
        vlq(&mut track, t - now);
        now = *t;
        track.extend_from_slice(bytes);
    }
    vlq(&mut track, last - now);
    track.extend_from_slice(&[0xff, 0x2f, 0x00]);
    let mut f = Vec::new();
    f.extend_from_slice(b"MThd");
    f.extend_from_slice(&6u32.to_be_bytes());
    f.extend_from_slice(&0u16.to_be_bytes());
    f.extend_from_slice(&1u16.to_be_bytes());
    f.extend_from_slice(&PPQ.to_be_bytes());
    f.extend_from_slice(b"MTrk");
    f.extend_from_slice(&(track.len() as u32).to_be_bytes());
    f.extend_from_slice(&track);
    f
}

/// Where exports go: ~/Music/NIRUBEAT, or when that cannot be made,
/// ~/.local/share/nirux-audio/nirubeat-midi.
pub fn export_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let music = home.join("Music").join("NIRUBEAT");
    if std::fs::create_dir_all(&music).is_ok() {
        return Some(music);
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let alt = data.join("nirux-audio").join("nirubeat-midi");
    std::fs::create_dir_all(&alt).ok()?;
    Some(alt)
}

/// Lower case letters and digits joined by '-'.
fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The file name of an export, e.g. "nirubeat-ritual-pattern-a-120bpm.mid".
pub fn file_name(kit: &str, what: What, bpm: f64) -> String {
    let w = match what {
        What::Pattern(p) => format!("pattern-{}", (b'a' + p as u8) as char),
        What::All => "patterns".into(),
        What::Song => "song".into(),
    };
    let k = slug(kit);
    let k = if k.is_empty() {
        String::new()
    } else {
        format!("{k}-")
    };
    format!("nirubeat-{k}{w}-{}bpm.mid", bpm.round() as i64)
}

/// Write an export into `dir` (a new file: "-2", "-3" when the name is
/// taken). Returns the path, or why not.
pub fn export_to(
    dir: &Path,
    shared: &Shared,
    what: What,
    swing: f64,
    bpm: f64,
) -> Result<PathBuf, String> {
    let Some((notes, markers, end)) = collect(shared, what, swing, bpm) else {
        return Err(match what {
            What::Song => "the song chain is empty".into(),
            _ => "no steps to export".into(),
        });
    };
    let kit = shared.preset_name();
    let base = file_name(&kit, what, bpm);
    let stem = base.trim_end_matches(".mid").to_string();
    let mut path = dir.join(&base);
    let mut k = 2;
    while path.exists() && k < 1000 {
        path = dir.join(format!("{stem}-{k}.mid"));
        k += 1;
    }
    let title = format!("NIRUBEAT {}", stem.trim_start_matches("nirubeat-"));
    let bytes = smf(&title, bpm, &notes, &markers, end);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

/// The path as the owner reads it (~ for the home folder).
pub fn tilde(path: &Path) -> String {
    let s = path.to_string_lossy().into_owned();
    match std::env::var("HOME") {
        Ok(h) if !h.is_empty() && s.starts_with(&h) => format!("~{}", &s[h.len()..]),
        _ => s,
    }
}

/// Open a folder in the desktop's file manager (in the background).
pub fn open_folder(dir: &Path) {
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        if let Ok(mut c) = std::process::Command::new("xdg-open")
            .arg(&dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            let _ = c.wait();
        }
    });
}

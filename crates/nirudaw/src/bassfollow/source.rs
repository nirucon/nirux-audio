//! 1.12.0 bass-follow: the project's side of BASS FOLLOW. Which tracks
//! can be a rhythm or a pitch source, reading them over the range (audio
//! in pieces, so a long song is never read whole), the key, the part
//! ends, the clip APPLY adds (one undo step) and the sound PREVIEW plays.
use super::detect;
use super::{Bass, Chord, Hit, Key, Quality, Settings, Style};
use crate::model::{Clip, ClipData, ClipX, LyricKind, MidiTake, Note, Project, Track, TrackKind};
use crate::ops::Op;
use crate::tempo::TempoMap;
use std::path::Path;
use std::sync::Arc;

/// Audio is read in pieces this long (seconds), each with this much
/// around it.
const CHUNK_S: f64 = 30.0;
const PAD_S: f64 = 1.0;

/// Where the rhythm comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rhythm {
    /// None: the style's own grid.
    None,
    /// The kick notes (GM 35 and 36) of a drum MIDI track.
    MidiKick(u32),
    /// The note starts of a MIDI track.
    MidiNotes(u32),
    /// The kick of recorded drums (`true`: a kick close mic).
    AudioKick(u32, bool),
    /// The hits and chugs of a guitar (or any audio) track.
    AudioHits(u32),
}

/// Where the pitch comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pitch {
    /// The song's key, with a chord picked per part (or the chords of
    /// the LYRICS & CHORDS lane).
    Key,
    /// The roots of a guitar (audio) track.
    Guitar(u32),
    /// The chords of a MIDI track.
    MidiChords(u32),
}

impl Rhythm {
    pub fn track(self) -> Option<u32> {
        match self {
            Rhythm::None => None,
            Rhythm::MidiKick(t)
            | Rhythm::MidiNotes(t)
            | Rhythm::AudioKick(t, _)
            | Rhythm::AudioHits(t) => Some(t),
        }
    }
}

impl Pitch {
    pub fn track(self) -> Option<u32> {
        match self {
            Pitch::Key => None,
            Pitch::Guitar(t) | Pitch::MidiChords(t) => Some(t),
        }
    }
}

/// A drum track by its name (a kit, overheads, a kick mic).
fn drum_name(name: &str) -> bool {
    let n = name.to_lowercase();
    crate::drumsmidi::piece_of_name(name).is_some()
        || crate::drumsmidi::room_name(name)
        || ["drum", "kit", "trummor", "perc"]
            .iter()
            .any(|w| n.contains(w))
}

/// A guitar track by its name.
fn guitar_name(name: &str) -> bool {
    let n = name.to_lowercase();
    ["gtr", "guit", "gitarr", "riff", "rhythm", "di"]
        .iter()
        .any(|w| n.contains(w))
}

fn has_audio(t: &Track) -> bool {
    t.clips
        .iter()
        .any(|c| matches!(c.data, ClipData::Audio { .. }))
}

fn has_midi(t: &Track) -> bool {
    t.clips.iter().any(|c| c.is_midi())
}

/// The rhythm sources (with their names), the best first, and NONE last.
pub fn rhythms(p: &Project, target: u32) -> Vec<(Rhythm, String)> {
    let mut kick = Vec::new();
    let mut hits = Vec::new();
    let mut notes = Vec::new();
    for t in p.tracks.iter().filter(|t| t.id != target) {
        if matches!(t.kind, TrackKind::Bus | TrackKind::Vca) {
            continue;
        }
        if has_midi(t) && t.hits() {
            kick.push((Rhythm::MidiKick(t.id), format!("KICK OF {}", t.name)));
        } else if has_midi(t) {
            notes.push((Rhythm::MidiNotes(t.id), format!("NOTES OF {}", t.name)));
        }
        if has_audio(t) {
            if drum_name(&t.name) {
                let close =
                    crate::drumsmidi::piece_of_name(&t.name) == Some(crate::drumsmidi::Piece::Kick);
                kick.push((
                    Rhythm::AudioKick(t.id, close),
                    format!("KICK OF {}", t.name),
                ));
            } else {
                hits.push((Rhythm::AudioHits(t.id), format!("HITS OF {}", t.name)));
            }
        }
    }
    // A kick close mic before the kit it is part of.
    kick.sort_by_key(|(r, _)| !matches!(r, Rhythm::MidiKick(_) | Rhythm::AudioKick(_, true)));
    hits.sort_by_key(|(r, _)| {
        let name = r
            .track()
            .and_then(|id| p.track(id))
            .map(|t| t.name.clone())
            .unwrap_or_default();
        !guitar_name(&name)
    });
    let mut v = kick;
    v.extend(hits);
    v.extend(notes);
    v.push((Rhythm::None, "NONE (THE STYLE'S GRID)".into()));
    v
}

/// The pitch sources (with their names), the best first, THE KEY last.
pub fn pitches(p: &Project, target: u32) -> Vec<(Pitch, String)> {
    let mut gtr = Vec::new();
    let mut midi = Vec::new();
    for t in p.tracks.iter().filter(|t| t.id != target) {
        if matches!(t.kind, TrackKind::Bus | TrackKind::Vca) {
            continue;
        }
        if has_audio(t) && !drum_name(&t.name) {
            gtr.push((Pitch::Guitar(t.id), format!("ROOTS OF {}", t.name)));
        }
        if has_midi(t) && !t.hits() {
            midi.push((Pitch::MidiChords(t.id), format!("CHORDS OF {}", t.name)));
        }
    }
    gtr.sort_by_key(|(r, _)| {
        let name = r
            .track()
            .and_then(|id| p.track(id))
            .map(|t| t.name.clone())
            .unwrap_or_default();
        !guitar_name(&name)
    });
    let mut v = gtr;
    v.extend(midi);
    v.push((Pitch::Key, "THE KEY (PER PART)".into()));
    v
}

/// The track BASS FOLLOW writes to when none is given: the selected
/// instrument track, else one with NIRUBASS, else one named bass.
pub fn target_of(p: &Project, selected: Option<u32>) -> Option<u32> {
    // An instrument track that is no drum kit.
    let inst = |t: &&Arc<Track>| t.kind == TrackKind::Instrument && !t.hits();
    if let Some(t) = selected.and_then(|id| p.track(id)).filter(inst) {
        return Some(t.id);
    }
    p.tracks
        .iter()
        .filter(inst)
        .find(|t| {
            t.instrument
                .as_ref()
                .is_some_and(|s| s.plugin == "nirubass")
        })
        .or_else(|| {
            p.tracks
                .iter()
                .filter(inst)
                .find(|t| t.name.to_lowercase().contains("bass"))
        })
        .map(|t| t.id)
}

/// Whether the track plays NIRUBASS (the keyswitches are its own).
pub fn plays_nirubass(t: &Track) -> bool {
    t.instrument
        .as_ref()
        .is_some_and(|s| s.plugin == "nirubass")
}

/// The tuning NIRUBASS is set to on the track (its `tuning` and
/// `strings` parameters), if it says.
pub fn bass_of(t: &Track) -> Option<Bass> {
    let s = t.instrument.as_ref().filter(|s| s.plugin == "nirubass")?;
    let tun = crate::model::state_param(&s.state, "tuning")?;
    let tuning = match tun.trim().to_ascii_lowercase().as_str() {
        "e" | "0" | "0.0" => 0,
        "b" | "1" | "1.0" => 1,
        "f#" | "fs" | "2" | "2.0" => 2,
        x if x.starts_with("e ") || x.starts_with("e,") => 0,
        x if x.starts_with("b ") || x.starts_with("b,") => 1,
        x if x.starts_with("f#") => 2,
        _ => return None,
    };
    let strings = crate::model::state_param(&s.state, "strings")
        .map(|v| {
            let v = v.trim();
            if v.starts_with('5') || v == "1" || v == "1.0" {
                5
            } else {
                4
            }
        })
        .unwrap_or(4);
    Some(Bass { tuning, strings })
}

// ---------------------------------------------------------------- reading

/// What reads a piece of a track's sound: the samples, the piece's
/// first project sample, and the part of it that counts (`s0..s1`).
pub type OnPiece<'a> = dyn FnMut(&[f32], u64, u64, u64) + 'a;
/// A guitar read: its hits, its root stretches, and each hit's beat,
/// chug and root for the preview.
pub type GuitarRead = (Vec<Hit>, Vec<Chord>, Vec<(f64, bool, Option<u8>)>);
/// A stereo sound (left, right).
pub type Stereo = (Vec<f32>, Vec<f32>);

/// What the sources gave over the ranges (beats): the rhythm's hits,
/// the guitar's hits (the pitch source's, for DOUBLE GUITAR and the
/// preview), the chords (guitar or MIDI; empty for THE KEY) and the
/// guitar's hits with their roots for the preview.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub hits: Vec<Hit>,
    pub ghits: Vec<Hit>,
    pub chords: Vec<Chord>,
    /// The guitar's hits as read: beat, chug, root (None: not read).
    pub marks: Vec<(f64, bool, Option<u8>)>,
}

/// The audio of `track` over project samples `s0..s1` in pieces: `f`
/// gets each piece (from sample `r0`) and the part of it that counts
/// (`c0..c1`).
fn pieces(
    dir: &Path,
    p: &Project,
    track: u32,
    s0: u64,
    s1: u64,
    progress: &mut dyn FnMut(f32),
    f: &mut OnPiece<'_>,
) -> Result<(), String> {
    let rate = p.sample_rate.max(1);
    let chunk = (CHUNK_S * rate as f64) as u64;
    let pad = (PAD_S * rate as f64) as u64;
    let mut c0 = s0;
    while c0 < s1 {
        let c1 = (c0 + chunk).min(s1);
        let (r0, r1) = (c0.saturating_sub(pad).max(s0.saturating_sub(pad)), c1 + pad);
        let x = crate::tempofrom::read_sum(dir, p, &[track], r0, r1)?;
        f(&x, r0, c0, c1);
        progress(((c1 - s0) as f64 / (s1 - s0).max(1) as f64) as f32);
        c0 = c1;
    }
    Ok(())
}

/// The samples a range is read over (a little before, for a hit on its
/// first beat).
fn samples(tm: &TempoMap, span: (f64, f64)) -> (u64, u64) {
    let a = (tm.beat_to_sample(span.0) - 0.05 * tm.samples_per_beat(span.0)).max(0.0);
    (a as u64, tm.beat_to_sample(span.1).max(0.0) as u64)
}

/// The kick hits of an audio track over `span` (beats).
pub fn audio_kicks(
    dir: &Path,
    p: &Project,
    track: u32,
    close: bool,
    span: (f64, f64),
    sens: f32,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<Hit>, String> {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let (s0, s1) = samples(&tm, span);
    let rate = p.sample_rate.max(1);
    let mut out = Vec::new();
    pieces(dir, p, track, s0, s1, progress, &mut |x, r0, c0, c1| {
        for (at, vel) in detect::kicks(x, rate, sens, close) {
            let s = r0 + at;
            if s >= c0 && s < c1 {
                out.push(Hit {
                    beat: tm.sample_to_beat(s as f64),
                    vel,
                    chug: false,
                });
            }
        }
    })?;
    Ok(out)
}

/// The hits and roots of a guitar (audio) track over `span`: its hits
/// (beats, chugs marked, velocity from the peak), its chords (one per
/// stretch with one root) and the marks for the preview.
pub fn audio_guitar(
    dir: &Path,
    p: &Project,
    track: u32,
    span: (f64, f64),
    sens: f32,
    progress: &mut dyn FnMut(f32),
) -> Result<GuitarRead, String> {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let (s0, s1) = samples(&tm, span);
    let rate = p.sample_rate.max(1);
    let mut all: Vec<detect::GuitarHit> = Vec::new();
    pieces(dir, p, track, s0, s1, progress, &mut |x, r0, c0, c1| {
        for mut g in detect::guitar(x, rate, sens) {
            let s = r0 + g.at;
            if s >= c0 && s < c1 {
                g.at = s;
                g.end += r0;
                all.push(g);
            }
        }
    })?;
    let top = {
        let mut v: Vec<f32> = all.iter().map(|g| g.peak).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(((v.len().max(1) - 1) as f32 * 0.9) as usize)
            .copied()
            .unwrap_or(1.0)
    };
    let db = |v: f32| 20.0 * v.max(1e-9).log10();
    let hits = all
        .iter()
        .map(|g| Hit {
            beat: tm.sample_to_beat(g.at as f64),
            vel: crate::drumsmidi::velocity(db(g.peak), db(top), 30.0),
            chug: g.chug,
        })
        .collect();
    let marks = all
        .iter()
        .map(|g| (tm.sample_to_beat(g.at as f64), g.chug, g.pc))
        .collect();
    let chords = detect::stretches(&all, rate)
        .into_iter()
        .map(|(a, b, pc, conf)| Chord {
            start: tm.sample_to_beat(a as f64),
            end: tm.sample_to_beat(b as f64).min(span.1),
            root: pc,
            quality: Quality::Power,
            conf,
        })
        .collect();
    Ok((hits, chords, marks))
}

/// The notes a MIDI track plays over `span` (absolute beats; muted
/// clips and notes left out; loops and comps as they play).
pub fn midi_notes(p: &Project, track: u32, span: (f64, f64)) -> Vec<Note> {
    let Some(t) = p.track(track) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for c in t.clips.iter().filter(|c| !c.mute) {
        let ClipData::Midi { len, .. } = &c.data else {
            continue;
        };
        if c.start >= span.1 || c.start + len <= span.0 {
            continue;
        }
        let Some(take) = c.played_midi() else {
            continue;
        };
        for n in take.notes.iter().filter(|n| !n.muted()) {
            let at = c.start + n.start();
            let end = (c.start + n.end()).min(c.start + len);
            if at < span.1 && end > span.0 && at < c.start + len {
                out.push(Note(at, end - at, n.key(), n.vel(), n.4));
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The kick notes of a drum track (GM 35 and 36) as hits.
pub fn midi_kicks(p: &Project, track: u32, span: (f64, f64)) -> Vec<Hit> {
    let mut v: Vec<Hit> = midi_notes(p, track, span)
        .into_iter()
        .filter(|n| matches!(n.key(), 35 | 36) && n.start() >= span.0 - 1e-9)
        .map(|n| Hit {
            beat: n.start(),
            vel: n.vel(),
            chug: false,
        })
        .collect();
    v.dedup_by(|b, a| (b.beat - a.beat).abs() < 1.0 / 64.0);
    v
}

/// The note starts of a MIDI track as hits (a chord is one hit).
pub fn midi_starts(p: &Project, track: u32, span: (f64, f64)) -> Vec<Hit> {
    let mut v: Vec<Hit> = Vec::new();
    for n in midi_notes(p, track, span)
        .into_iter()
        .filter(|n| n.start() >= span.0 - 1e-9)
    {
        match v.last_mut() {
            Some(l) if n.start() - l.beat < 1.0 / 32.0 => l.vel = l.vel.max(n.vel()),
            _ => v.push(Hit {
                beat: n.start(),
                vel: n.vel(),
                chug: n.len() < 0.2,
            }),
        }
    }
    v
}

/// The root of the pitch classes sounding together (`low` the lowest
/// note's): the one the most chord tones stand on (a fifth, a third,
/// a seventh), the lowest note on a tie. And its quality.
pub fn chord_root(pcs: &[u8], low: u8) -> (u8, Quality) {
    let has = |r: u8, i: u8| pcs.contains(&((r + i) % 12));
    let mut best = (f32::MIN, low % 12);
    for &r in pcs {
        let mut s = 0.0;
        if has(r, 7) {
            s += 2.0;
        }
        if has(r, 4) || has(r, 3) {
            s += 1.5;
        }
        if has(r, 10) || has(r, 11) {
            s += 0.5;
        }
        if has(r, 6) && has(r, 3) && !has(r, 7) {
            s += 1.5;
        }
        if r == low % 12 {
            s += 1.0;
        }
        if s > best.0 {
            best = (s, r);
        }
    }
    let r = best.1;
    let q = if has(r, 4) && has(r, 7) {
        Quality::Major
    } else if has(r, 3) && has(r, 7) {
        Quality::Minor
    } else if has(r, 3) && has(r, 6) {
        Quality::Dim
    } else if has(r, 4) {
        Quality::Major
    } else if has(r, 3) {
        Quality::Minor
    } else {
        Quality::Power
    };
    (r, q)
}

/// The chords of a MIDI track over `span`: a new one wherever the notes
/// sounding together change their root; silence ends a chord.
pub fn midi_chords(p: &Project, track: u32, span: (f64, f64)) -> Vec<Chord> {
    let notes = midi_notes(p, track, span);
    let mut cuts: Vec<f64> = notes.iter().flat_map(|n| [n.start(), n.end()]).collect();
    cuts.push(span.0);
    cuts.push(span.1);
    cuts.retain(|c| *c >= span.0 - 1e-9 && *c <= span.1 + 1e-9);
    cuts.sort_by(|a, b| a.total_cmp(b));
    cuts.dedup_by(|b, a| (*b - *a).abs() < 1.0 / 64.0);
    let mut out: Vec<Chord> = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mid = 0.5 * (a + b);
        let on: Vec<&Note> = notes
            .iter()
            .filter(|n| n.start() <= mid && n.end() > mid)
            .collect();
        if on.is_empty() {
            continue;
        }
        let low = on.iter().map(|n| n.key()).min().unwrap_or(0);
        let mut pcs: Vec<u8> = on.iter().map(|n| n.key() % 12).collect();
        pcs.sort_unstable();
        pcs.dedup();
        let (root, quality) = chord_root(&pcs, low);
        match out.last_mut() {
            Some(l) if l.root == root && (a - l.end).abs() < 1.0 / 32.0 => l.end = b,
            _ => out.push(Chord {
                start: a,
                end: b,
                root,
                quality,
                conf: 1.0,
            }),
        }
    }
    out
}

/// Read the sources over each range (beats).
pub fn read(
    dir: &Path,
    p: &Project,
    rhythm: Rhythm,
    pitch: Pitch,
    spans: &[(f64, f64)],
    sens: f32,
    progress: &mut dyn FnMut(f32),
) -> Result<Found, String> {
    let mut f = Found::default();
    let n = spans.len().max(1) as f32;
    let same = matches!((rhythm, pitch), (Rhythm::AudioHits(a), Pitch::Guitar(b)) if a == b);
    for (k, span) in spans.iter().enumerate() {
        let base = k as f32 / n;
        let mut part = |x: f32, w: f32| progress(base + (x * w) / n);
        if let Pitch::Guitar(t) = pitch {
            let w = if same || rhythm.track().is_none() {
                1.0
            } else {
                0.5
            };
            let (h, c, m) = audio_guitar(dir, p, t, *span, sens, &mut |x| part(x, w))?;
            if same {
                f.hits.extend(h.iter().copied());
            }
            f.ghits.extend(h);
            f.chords.extend(c);
            f.marks.extend(m);
        }
        if let Pitch::MidiChords(t) = pitch {
            f.chords.extend(midi_chords(p, t, *span));
        }
        if !same {
            let off = if matches!(pitch, Pitch::Guitar(_)) {
                0.5
            } else {
                0.0
            };
            let hits = match rhythm {
                Rhythm::None => Vec::new(),
                Rhythm::MidiKick(t) => midi_kicks(p, t, *span),
                Rhythm::MidiNotes(t) => midi_starts(p, t, *span),
                Rhythm::AudioKick(t, close) => {
                    audio_kicks(dir, p, t, close, *span, sens, &mut |x| {
                        progress(base + (off + x * (1.0 - off)) / n)
                    })?
                }
                Rhythm::AudioHits(t) => {
                    audio_guitar(dir, p, t, *span, sens, &mut |x| {
                        progress(base + (off + x * (1.0 - off)) / n)
                    })?
                    .0
                }
            };
            f.hits.extend(hits);
        }
    }
    progress(1.0);
    Ok(f)
}

// -------------------------------------------------------- key and parts

/// The key of the song the range starts in (its SONG row key), if it
/// gives one.
pub fn song_key(p: &Project, span: (f64, f64)) -> Option<super::Key> {
    p.songs
        .iter()
        .find(|s| span.0 >= s.start - 1e-6 && span.0 < s.end)
        .or_else(|| p.songs.iter().find(|s| s.start < span.1 && s.end > span.0))
        .and_then(|s| super::parse_key(&s.key))
}

/// A key from the roots heard: the minor or major key (minor first, the
/// music this is for) whose scale holds the most of the chords' time,
/// its tonic sounding the longest; None without chords.
pub fn guess_key(ch: &[Chord]) -> Option<super::Key> {
    if ch.is_empty() {
        return None;
    }
    let mut dur = [0.0f64; 12];
    for c in ch {
        dur[c.root as usize % 12] += (c.end - c.start).max(0.0);
    }
    let first = ch[0].root;
    let last = ch[ch.len() - 1].root;
    let minor = crate::scales::find("minor")?;
    let major = crate::scales::find("major")?;
    let mut best: Option<(f64, super::Key)> = None;
    for scale in [minor, major] {
        for tonic in 0..12u8 {
            let k = super::Key { tonic, scale };
            let mut s = 0.0;
            for (pc, d) in dur.iter().enumerate() {
                if k.has(pc as u8) {
                    s += d;
                } else {
                    s -= 2.0 * d;
                }
            }
            s += dur[tonic as usize] * 1.5;
            if first == tonic {
                s += 0.5;
            }
            if last == tonic {
                s += 0.5;
            }
            if best.as_ref().is_none_or(|b| s > b.0 + 1e-9) {
                best = Some((s, k));
            }
        }
    }
    best.map(|b| b.1)
}

/// The key a line uses and where it came from.
pub fn key_for(p: &Project, span: (f64, f64), chords: &[Chord], bass: Bass) -> (Key, &'static str) {
    if let Some(k) = song_key(p, span) {
        return (k, "THE SONG'S KEY");
    }
    if let Some(k) = guess_key(chords) {
        return (k, "HEARD FROM THE ROOTS");
    }
    // The open low string's minor (E, B or F#).
    (
        Key::minor(bass.open_keys()[0] % 12),
        "THE LOW STRING'S MINOR",
    )
}

/// The parts that overlap `span` (in time order).
pub fn parts_in(p: &Project, span: (f64, f64)) -> Vec<&crate::model::Part> {
    let mut v: Vec<&crate::model::Part> = p
        .parts
        .iter()
        .filter(|x| x.start < span.1 - 1e-6 && x.end > span.0 + 1e-6)
        .collect();
    v.sort_by(|a, b| a.start.total_cmp(&b.start));
    v
}

/// Where fills go: the part starts and ends (and song ends) inside the
/// range; without parts, every 8 bars.
pub fn ends(p: &Project, span: (f64, f64)) -> Vec<f64> {
    let mut v: Vec<f64> = Vec::new();
    for x in &p.parts {
        v.push(x.start);
        v.push(x.end);
    }
    for s in &p.songs {
        v.push(s.end);
    }
    v.retain(|e| *e > span.0 + 1e-6 && *e < span.1 - 1e-6);
    if v.is_empty() {
        let tm = TempoMap::new(&p.time, p.sample_rate);
        let mut b = tm.next_bar_line(span.0 - 1e-6);
        let mut n = 0;
        while b < span.1 - 1e-6 && n < 10_000 {
            if n > 0 && n % 8 == 0 {
                v.push(b);
            }
            b = tm.next_bar_line(b + 1e-6);
            n += 1;
        }
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v.dedup_by(|b, a| (*b - *a).abs() < 1e-6);
    v
}

/// THE KEY's chords over `span`: each part with its picked root (None:
/// AUTO, the LYRICS & CHORDS lane's chords in it, else the key's tonic),
/// and the stretches outside the parts the same way.
pub fn key_chords(
    p: &Project,
    key: Key,
    span: (f64, f64),
    picks: &[(u32, Option<u8>)],
) -> Vec<Chord> {
    let lane: Vec<(f64, u8, Quality)> = p
        .lyrics
        .iter()
        .filter(|l| l.kind == LyricKind::Chord)
        .filter_map(|l| super::parse_chord(&l.text).map(|(r, q)| (l.beat, r, q)))
        .collect();
    let tonic = Chord {
        start: span.0,
        end: span.1,
        root: key.tonic,
        quality: key.quality_on(key.tonic),
        conf: 1.0,
    };
    // A stretch `a..b` from the lane (or the tonic, or what played
    // before when the lane says nothing at its start).
    let from_lane = |a: f64, b: f64, out: &mut Vec<Chord>| {
        let before = lane.iter().rev().find(|l| l.0 <= a + 1e-6);
        let mut cur = before
            .map(|l| (l.1, l.2))
            .unwrap_or((tonic.root, tonic.quality));
        let mut at = a;
        for l in lane.iter().filter(|l| l.0 > a + 1e-6 && l.0 < b - 1e-6) {
            out.push(Chord {
                start: at,
                end: l.0,
                root: cur.0,
                quality: cur.1,
                conf: 1.0,
            });
            cur = (l.1, l.2);
            at = l.0;
        }
        out.push(Chord {
            start: at,
            end: b,
            root: cur.0,
            quality: cur.1,
            conf: 1.0,
        });
    };
    let mut out = Vec::new();
    let mut at = span.0;
    for part in parts_in(p, span) {
        let (a, b) = (part.start.max(span.0), part.end.min(span.1));
        if a > at + 1e-6 {
            from_lane(at, a, &mut out);
        }
        match picks.iter().find(|x| x.0 == part.id).and_then(|x| x.1) {
            Some(pc) => out.push(Chord {
                start: a.max(at),
                end: b,
                root: pc,
                quality: key.quality_on(pc),
                conf: 1.0,
            }),
            None => from_lane(a.max(at), b, &mut out),
        }
        at = at.max(b);
    }
    if at < span.1 - 1e-6 {
        from_lane(at, span.1, &mut out);
    }
    out.retain(|c| c.end > c.start + 1e-6);
    out
}

// ------------------------------------------------------------- the line

/// A line made for some ranges: per range the notes (absolute beats),
/// and the key it used.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub lines: Vec<((f64, f64), Vec<Note>)>,
    pub key: Key,
    pub key_from: &'static str,
    /// The chords it followed (THE KEY's or the source's).
    pub chords: Vec<Chord>,
}

impl Line {
    pub fn count(&self) -> usize {
        self.lines
            .iter()
            .map(|(_, n)| super::played(n).count())
            .sum()
    }

    /// The lowest note played.
    pub fn lowest(&self) -> Option<u8> {
        self.lines
            .iter()
            .flat_map(|(_, n)| super::played(n).map(|x| x.key()))
            .min()
    }
}

/// The line for `spans` from what was read (`key`: a key given, else
/// `key_for`).
pub fn line(
    p: &Project,
    spans: &[(f64, f64)],
    pitch: Pitch,
    f: &Found,
    s: &Settings,
    picks: &[(u32, Option<u8>)],
    key: Option<Key>,
) -> Line {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let first = spans.first().copied().unwrap_or((0.0, 0.0));
    let (key, key_from) = match key {
        Some(k) => (k, "GIVEN"),
        None => key_for(p, first, &f.chords, s.bass),
    };
    let mut lines = Vec::new();
    let mut used = Vec::new();
    for span in spans {
        let chords: Vec<Chord> = if pitch == Pitch::Key {
            key_chords(p, key, *span, picks)
        } else {
            f.chords
                .iter()
                .filter(|c| c.end > span.0 && c.start < span.1)
                .copied()
                .collect()
        };
        let hits: &[Hit] = if s.style == Style::DoubleGuitar && !f.ghits.is_empty() {
            &f.ghits
        } else {
            &f.hits
        };
        let ends = ends(p, *span);
        let inp = super::Input {
            hits,
            chords: &chords,
            key,
            span: *span,
            ends: &ends,
            tm: &tm,
        };
        lines.push((*span, super::generate(&inp, s)));
        used.extend(chords);
    }
    Line {
        lines,
        key,
        key_from,
        chords: used,
    }
}

/// The clip of a line over `span` (notes from its start).
pub fn line_clip(span: (f64, f64), notes: &[Note]) -> Clip {
    let notes = notes
        .iter()
        .map(|n| Note(n.0 - span.0, n.1, n.2, n.3, n.4))
        .collect();
    Clip {
        id: 0,
        start: span.0,
        name: "BASS FOLLOW".into(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len: span.1 - span.0,
            takes: vec![MidiTake {
                notes,
                cc: Vec::new(),
            }],
            looped: None,
        },
        color: None,
        comp: Vec::new(),
        x: ClipX::default(),
    }
}

/// The clips of `target` a line over `spans` plays over (not muted).
pub fn covered(p: &Project, target: u32, spans: &[(f64, f64)]) -> Vec<Arc<Clip>> {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let Some(t) = p.track(target) else {
        return Vec::new();
    };
    t.clips
        .iter()
        .filter(|c| !c.mute)
        .filter(|c| {
            let end = crate::model::clip_end(c, &tm);
            spans
                .iter()
                .any(|s| c.start < s.1 - 1e-6 && end > s.0 + 1e-6)
        })
        .cloned()
        .collect()
}

/// APPLY: one undo step. The clips of the track the line plays over are
/// muted (kept), a clip per range is added.
pub fn apply_op(p: &Project, target: u32, line: &Line) -> Op {
    let spans: Vec<(f64, f64)> = line.lines.iter().map(|l| l.0).collect();
    let mut ops: Vec<Op> = covered(p, target, &spans)
        .into_iter()
        .map(|c| {
            let mut c = (*c).clone();
            c.mute = true;
            Op::SetClip { clip: c }
        })
        .collect();
    for (span, notes) in &line.lines {
        ops.push(Op::AddClip {
            track: target,
            clip: line_clip(*span, notes),
        });
    }
    Op::Batch { ops }
}

// ------------------------------------------------------------ preview

/// The project PREVIEW renders: the sources and the bass track alone (its
/// clips under the line muted, the line's clips on it), the rest muted.
/// `bass`: false leaves the bass track muted (the A side).
pub fn preview_project(
    p: &Project,
    target: u32,
    sources: &[u32],
    line: &Line,
    bass: bool,
) -> Project {
    let mut q = p.clone();
    let spans: Vec<(f64, f64)> = line.lines.iter().map(|l| l.0).collect();
    let under: Vec<u32> = covered(p, target, &spans).iter().map(|c| c.id).collect();
    let mut ids: Vec<u32> = Vec::new();
    for _ in &line.lines {
        ids.push(q.new_id());
    }
    for t in q.tracks.iter_mut() {
        let t = Arc::make_mut(t);
        t.solo = false;
        if t.id == target {
            t.mute = !bass;
            for c in t.clips.iter_mut() {
                if under.contains(&c.id) {
                    Arc::make_mut(c).mute = true;
                }
            }
            for ((span, notes), id) in line.lines.iter().zip(&ids) {
                let mut c = line_clip(*span, notes);
                c.id = *id;
                t.clips.push(Arc::new(c));
            }
            t.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        } else if sources.contains(&t.id) {
            t.mute = false;
        } else if !matches!(t.kind, TrackKind::Bus | TrackKind::Vca) {
            t.mute = true;
        }
    }
    q
}

/// A plain sketch voice for PREVIEW when the bass track has no
/// instrument: a soft sawtooth through a low pass, plucked (mono, from
/// project sample `s0`).
pub fn sketch(notes: &[Note], tm: &TempoMap, rate: u32, s0: u64, len: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; len];
    for n in super::played(notes) {
        let a = tm.beat_to_sample(n.start()).round() as i64 - s0 as i64;
        let b = tm.beat_to_sample(n.end()).round() as i64 - s0 as i64;
        if b <= 0 || a >= len as i64 {
            continue;
        }
        let f = 440.0 * 2f64.powf((n.key() as f64 - 69.0) / 12.0);
        let amp = 0.25 * (n.vel() as f64 / 127.0);
        let fade = (0.004 * rate as f64) as i64;
        let mut ph = 0.0f64;
        let mut lp = 0.0f64;
        let k = 1.0 - (-std::f64::consts::TAU * 600.0 / rate as f64).exp();
        let mut i = a.max(0);
        let end = (b + fade).min(len as i64);
        while i < end {
            let t = (i - a) as f64 / rate as f64;
            let saw = 2.0 * ph - 1.0;
            ph = (ph + f / rate as f64).fract();
            lp += k * (saw - lp);
            let att = ((i - a) as f64 / fade.max(1) as f64).min(1.0);
            let rel = if i >= b {
                1.0 - (i - b) as f64 / fade.max(1) as f64
            } else {
                1.0
            };
            let env = att * rel * (0.35 + 0.65 * (-t * 3.0).exp());
            out[i as usize] += (amp * env * lp) as f32;
            i += 1;
        }
    }
    out
}

/// PREVIEW's two sides from `from` (beats) for `secs`: the sources alone
/// and the bass alone (stereo each). The bass track's own instrument
/// plays the line; without one, the sketch voice.
pub fn preview(
    dir: &Path,
    p: &Project,
    target: u32,
    sources: &[u32],
    line: &Line,
    from: f64,
    to: f64,
) -> (Stereo, Stereo) {
    let a = preview_project(p, target, sources, line, false);
    let src = crate::export::render_range(&a, dir, None, from, to);
    let has_inst = p.track(target).is_some_and(|t| t.instrument.is_some());
    let bass = if has_inst {
        let b = preview_project(p, target, sources, line, true);
        crate::export::render_range(&b, dir, Some(target), from, to)
    } else {
        let tm = TempoMap::new(&p.time, p.sample_rate);
        let s0 = tm.beat_to_sample(from).round().max(0.0) as u64;
        let notes: Vec<Note> = line
            .lines
            .iter()
            .flat_map(|l| l.1.iter().copied())
            .collect();
        let m = sketch(&notes, &tm, p.sample_rate.max(1), s0, src.0.len());
        (m.clone(), m)
    };
    (src, bass)
}

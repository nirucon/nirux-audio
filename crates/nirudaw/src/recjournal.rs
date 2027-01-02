//! 1.20 recover: the record journal and take recovery.
//!
//! A recording's WAV files survive a crash (their header is right on
//! disk every few seconds), but the clips are made when the recording
//! stops and reach the project file at the next save or autosave: an
//! engine that dies in a take, or before the autosave after it, loses
//! the take from the project. The journal (`recjournal.json` in the
//! project folder) says what records where: the track, the file, its
//! channels, where the file's first frame plays and the count-in, punch
//! and loop that shape the clip. It is written on a thread of its own, in
//! order (never the audio thread, and the recording never waits for the
//! disk), when a recording starts, when the audio thread says where it
//! began, at each loop pass and when it ends.
//!
//! When a project opens, the files the journal names that an engine
//! which is gone recorded and the project does not use are offered (RECOVER n TAKES): recovered, they are placed
//! where they were recorded (the clip a normal stop would have made; a
//! take recorded where a clip starts joins it as a take), one undo step,
//! and a header a crash left short is repaired first. A save of the
//! project file drops the ended entries of the engine that saved (the
//! project has the takes, or the user decided against them); an autosave
//! does not (the project file may be opened instead of it). The entries
//! of an engine that is gone stay until they are recovered, discarded or
//! used by the project.
//!
//! 1.21: MIDI takes too. The notes, controllers, pitch bend and program
//! changes played while recording are held by the engine until the stop;
//! now they also go to a file of their own (`recjournal/ID.midi`, one
//! line per message, appended on the journal's thread a few times a
//! second; the audio thread only pushes them to its queue as before).
//! Recovered, they become the clip a stop would have made (loop passes,
//! FROM CURSOR, punch ranges and punches on the fly, RECORD QUANTIZE and
//! the MIDI record mode: MERGE and REPLACE work on the project as it is).
//! A MIDI take counts as in the project when every note of it is there.
use crate::engine::media::{parse_head, repair};
use crate::model::{
    next_take_name, AudioTake, Clip, ClipData, MidiTake, Project, Track, TrackKind,
};
use crate::ops::Op;
use crate::tempo::TempoMap;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;

/// The journal's file in the project folder.
pub const FILE: &str = "recjournal.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Journal {
    #[serde(default)]
    pub entries: Vec<Entry>,
}

/// Where a recording's files play (timeline samples) and what shapes the
/// clip made from them: what `clip_of` needs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Geom {
    /// The timeline sample the file's first frame was recorded at.
    pub start: i64,
    /// FROM CURSOR with handles: where the clip starts (the count-in
    /// before it stays in the file, hidden).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<i64>,
    /// The punch range (beats).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub punch: Option<(f64, f64)>,
    /// Loop recording: the loop (samples) and the file frame of each pass
    /// after the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_range: Option<(i64, i64)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looped: Vec<u64>,
}

/// One recording.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Unique: the engine's session and the recording's number.
    pub id: String,
    /// The engine that recorded it (`session()`).
    pub session: String,
    /// When it started (seconds since the epoch).
    #[serde(default)]
    pub when: u64,
    pub rate: u32,
    pub geom: Geom,
    /// Loop passes become takes of one clip.
    #[serde(default)]
    pub take_each: bool,
    /// The audio thread began writing (else nothing was recorded).
    #[serde(default)]
    pub started: bool,
    /// The recording stopped and its clips were made.
    #[serde(default)]
    pub ended: bool,
    pub tracks: Vec<JTrack>,
    /// 1.21: the MIDI recorded on armed instrument tracks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi: Option<JMidi>,
}

/// 1.21 recover: a recording's MIDI (the events are in `file`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JMidi {
    /// The events, relative to the project folder (`midi_file`).
    pub file: String,
    pub tracks: Vec<JMidiTrack>,
    /// How far the events are moved back (the output latency and the
    /// mix's delay), samples.
    pub md: i64,
    /// RECORD QUANTIZE (beats, 0 off) and the MIDI record mode
    /// (`overdub`) when it started.
    #[serde(default)]
    pub rq: f64,
    #[serde(default)]
    pub over: u8,
    /// Punch on the fly (REC while playing): the span punched in counts.
    #[serde(default)]
    pub fly: bool,
}

/// An armed instrument track of a recording.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JMidiTrack {
    pub track: u32,
    /// The track's name and instrument then (a track deleted since comes
    /// back with them).
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
}

/// One track's file of a recording.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JTrack {
    pub track: u32,
    /// The track's name then (a track deleted since comes back by it).
    pub name: String,
    /// The file, relative to the project folder.
    pub file: String,
    pub channels: u16,
    /// How far the recording is moved back (the round trip and the mix's
    /// delay), samples.
    pub d: i64,
}

/// A take the project does not have, offered for recovery.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub entry: String,
    pub file: String,
    pub track: u32,
    pub track_name: String,
    /// The track is gone: recovering it makes a new audio track.
    #[serde(default)]
    pub new_track: bool,
    /// The file's length and where it plays from (seconds).
    pub secs: f64,
    pub at_secs: f64,
    /// When it was recorded (seconds since the epoch).
    pub when: u64,
    /// The recording was still going on (the engine stopped in it).
    pub cut: bool,
    /// 1.21: a MIDI take (`file` is the events file and `#track`), and
    /// its notes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub midi: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub notes: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// This engine's session: its process and start time.
pub fn session() -> &'static str {
    static S: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    S.get_or_init(|| format!("{}-{}", std::process::id(), crate::project::now_secs()))
}

pub fn load(dir: &Path) -> Journal {
    std::fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Write the journal (atomically, synced: it must outlive a power cut);
/// an empty one removes the file.
pub fn save(dir: &Path, j: &Journal) -> Result<(), String> {
    let path = dir.join(FILE);
    prune_midi(dir, j);
    if j.entries.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_vec_pretty(j).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{FILE}.part"));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        f.write_all(&text).map_err(|e| e.to_string())?;
        let _ = f.sync_data();
    }
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

// ------------------------------------------------------------ 1.21 MIDI

/// The folder of the MIDI journal files (in the project folder).
pub const MIDI_DIR: &str = "recjournal";

/// The MIDI events file of entry `id`, relative to the project folder.
pub fn midi_file(id: &str) -> String {
    let id: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{MIDI_DIR}/{id}.midi")
}

/// MIDI files no entry names go (an entry recovered, discarded or
/// saved); the folder goes when it is empty.
fn prune_midi(dir: &Path, j: &Journal) {
    let d = dir.join(MIDI_DIR);
    let Ok(rd) = std::fs::read_dir(&d) else {
        return;
    };
    let keep: Vec<&str> = j
        .entries
        .iter()
        .filter_map(|e| e.midi.as_ref().map(|m| m.file.as_str()))
        .collect();
    for f in rd.flatten() {
        let name = format!("{MIDI_DIR}/{}", f.file_name().to_string_lossy());
        if !keep.contains(&name.as_str()) {
            let _ = std::fs::remove_file(f.path());
        }
    }
    let _ = std::fs::remove_dir(&d);
}

/// The lines of MIDI events ((timeline sample, message, loop pass)) and
/// punches on the fly ((timeline sample, in, loop pass)) in a journal
/// file: `e SAMPLE PASS B0 B1 B2` and `p SAMPLE 1|0 PASS`.
pub fn midi_lines(events: &[(i64, [u8; 3], usize)], punches: &[(i64, bool, usize)]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(events.len() * 24 + punches.len() * 16);
    for (at, d, pass) in events {
        let _ = writeln!(s, "e {at} {pass} {} {} {}", d[0], d[1], d[2]);
    }
    for (at, on, pass) in punches {
        let _ = writeln!(s, "p {at} {} {pass}", u8::from(*on));
    }
    s
}

/// What a MIDI journal file holds: its events and punches, in order. A
/// last line a crash cut short (no newline) or any line that does not
/// read is left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MidiRead {
    pub events: Vec<(i64, [u8; 3], usize)>,
    pub punches: Vec<(i64, bool, usize)>,
}

pub fn read_midi(path: &Path) -> MidiRead {
    let mut out = MidiRead::default();
    let Ok(b) = std::fs::read(path) else {
        return out;
    };
    let whole = match b.iter().rposition(|&c| c == b'\n') {
        Some(i) => &b[..=i],
        None => return out,
    };
    for line in String::from_utf8_lossy(whole).lines() {
        let w: Vec<&str> = line.split_ascii_whitespace().collect();
        match w.as_slice() {
            ["e", at, pass, a, b, c] => {
                if let (Ok(at), Ok(pass), Ok(a), Ok(b), Ok(c)) =
                    (at.parse(), pass.parse(), a.parse(), b.parse(), c.parse())
                {
                    out.events.push((at, [a, b, c], pass));
                }
            }
            ["p", at, on, pass] => {
                if let (Ok(at), Ok(on), Ok(pass)) = (at.parse(), on.parse::<u8>(), pass.parse()) {
                    out.punches.push((at, on != 0, pass));
                }
            }
            _ => {}
        }
    }
    out
}

/// Append `text` to the journal file `rel` (synced at most once a
/// second: a crash of the engine loses nothing, a power cut at most the
/// last second).
pub fn append(dir: &Path, rel: &str, text: &str) -> Result<(), String> {
    static SYNCED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let path = dir.join(rel);
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    let mut last = SYNCED.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(1)) {
        let _ = f.sync_data();
        *last = Some(std::time::Instant::now());
    }
    Ok(())
}

/// `append` on the journal's thread.
pub fn append_later(dir: &Path, rel: &str, text: String) {
    if text.is_empty() {
        return;
    }
    let (dir, rel) = (dir.to_path_buf(), rel.to_string());
    post(Box::new(move || logged("midi", append(&dir, &rel, &text))));
}

/// Punch on the fly: the span from the first punch in to the last punch
/// out after it (beats).
pub fn fly_punch(tm: &TempoMap, punches: &[(i64, bool, usize)]) -> Option<(f64, f64)> {
    let a = punches.iter().find(|p| p.1)?.0;
    let b = punches.iter().rev().find(|p| !p.1)?.0;
    (b > a).then(|| (tm.sample_to_beat(a as f64), tm.sample_to_beat(b as f64)))
}

/// How a recording's MIDI becomes clips.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MidiHow {
    /// The events are moved back by this (samples).
    pub md: i64,
    /// RECORD QUANTIZE (beats, 0 off).
    pub rq: f64,
    /// The MIDI record mode (`overdub::NEW`, `MERGE`, `REPLACE`).
    pub over: u8,
    /// Loop passes become takes (the project's `loop_takes`).
    pub take_each: bool,
}

/// The clip of the MIDI recorded (`events`: timeline sample, message,
/// loop pass; moved earlier by the output latency `md`; loop passes as
/// takes; trimmed to the punch range).
pub fn midi_clip(
    tm: &TempoMap,
    events: &[(i64, [u8; 3], usize)],
    g: &Geom,
    md: i64,
    take_each: bool,
) -> Option<Clip> {
    if events.is_empty() {
        return None;
    }
    let midi_take = crate::control::midi_take;
    let beat = |s: i64| tm.sample_to_beat((s - md).max(0) as f64);
    let clip = |start: f64, len: f64, takes: Vec<MidiTake>| Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: "rec".into(),
        mute: false,
        take: takes.len().saturating_sub(1),
        data: ClipData::Midi {
            len,
            takes,
            looped: None,
        },
    };
    if let (Some((ls, le)), false) = (g.loop_range, g.looped.is_empty()) {
        let (lb, eb) = (tm.sample_to_beat(ls as f64), tm.sample_to_beat(le as f64));
        let len = eb - lb;
        let passes = g.looped.len() + 1;
        let mut takes = Vec::new();
        for k in 0..passes {
            let ev: Vec<(f64, [u8; 3])> = events
                .iter()
                .filter(|e| e.2 == k)
                .map(|e| (beat(e.0) - lb, e.1))
                .collect();
            let t = midi_take(&ev, len);
            if !t.notes.is_empty() {
                takes.push(t);
            }
        }
        if !take_each && takes.len() > 1 {
            takes = takes.split_off(takes.len() - 1);
        }
        return (!takes.is_empty()).then(|| clip(lb, len, takes));
    }
    // FROM CURSOR with handles: notes in the count-in count only when
    // they come in at most a beat early (the player came in early).
    // 1.21: the cursor and the start are timeline places, not events:
    // the output latency moves only the events back (a take from a bar
    // line began a bar early).
    let at = |s: i64| tm.sample_to_beat(s.max(0) as f64);
    let early = g.cue.map(|c| at(c) - 1.0);
    let kept: Vec<&(i64, [u8; 3], usize)> = events
        .iter()
        .filter(|e| early.is_none_or(|b| beat(e.0) >= b))
        .collect();
    let first_ev = kept.first()?;
    let first = at(g.cue.unwrap_or(g.start)).min(beat(first_ev.0));
    let (start, end) = match g.punch {
        Some((a, b)) => (a, b),
        None => {
            let last = kept.iter().map(|e| beat(e.0)).fold(first, f64::max);
            let s = if tm.free {
                first.floor()
            } else {
                tm.bar_start(tm.bar_of(first).0)
            };
            let e = if tm.free {
                (last + 1.0).ceil()
            } else {
                tm.next_bar_line(last + 1e-6)
            };
            (s, e)
        }
    };
    let ev: Vec<(f64, [u8; 3])> = kept
        .iter()
        .map(|e| (beat(e.0) - start, e.1))
        .filter(|e| e.0 >= 0.0 && e.0 < end - start)
        .collect();
    let t = midi_take(&ev, end - start);
    (!t.notes.is_empty()).then(|| clip(start, end - start, vec![t]))
}

/// The time a MIDI recording played over (beats): the punch range, the
/// loop when it looped, else from where it started to its last message.
pub fn midi_range(
    tm: &TempoMap,
    events: &[(i64, [u8; 3], usize)],
    g: &Geom,
    md: i64,
) -> (f64, f64) {
    let beat = |s: i64| tm.sample_to_beat((s - md).max(0) as f64);
    if let Some(p) = g.punch {
        return p;
    }
    if let (Some((ls, le)), false) = (g.loop_range, g.looped.is_empty()) {
        return (tm.sample_to_beat(ls as f64), tm.sample_to_beat(le as f64));
    }
    let a = tm.sample_to_beat(g.cue.unwrap_or(g.start).max(0) as f64);
    let b = events.iter().map(|e| beat(e.0)).fold(a, f64::max);
    (a, b + 1e-6)
}

/// A MIDI punch (`c`, recorded over the punch range) inside one MIDI
/// clip of `t`: that clip with the punch's takes added (lined up) and
/// the newest comped in over the range. None when no clip holds it.
pub fn midi_punch_take(t: &Track, c: &Clip) -> Option<Clip> {
    let ClipData::Midi { len, takes, .. } = &c.data else {
        return None;
    };
    let (a, b) = (c.start, c.start + len);
    let host = t
        .clips
        .iter()
        .rev()
        .filter(|x| !x.mute && x.loop_len().is_none())
        .find(|x| match &x.data {
            ClipData::Midi { len: hl, .. } => x.start <= a + 1e-9 && x.start + hl >= b - 1e-9,
            _ => false,
        })?;
    let mut n = (**host).clone();
    let off = a - host.start;
    let ClipData::Midi { takes: ht, .. } = &mut n.data else {
        return None;
    };
    if ht.is_empty() {
        return None;
    }
    for tk in takes {
        let mut tk = tk.clone();
        for q in tk.notes.iter_mut() {
            q.0 += off;
        }
        for l in tk.cc.iter_mut() {
            for p in l.points.iter_mut() {
                p.0 += off;
            }
        }
        ht.push(tk);
    }
    let k = n.takes() - 1;
    crate::comp::swipe(&mut n, off, off + len, k);
    Some(n)
}

/// The clip the MIDI of a recording makes on each of `tracks`, quantized
/// like RECORD QUANTIZE says, and the Ops that put it in `p` in the MIDI
/// record mode: (Ops, punch takes). An AddClip is still to be stacked on
/// a clip at the same start, or named like a take.
pub fn midi_ops(
    p: &Project,
    tm: &TempoMap,
    events: &[(i64, [u8; 3], usize)],
    g: &Geom,
    tracks: &[u32],
    how: &MidiHow,
) -> (Vec<Op>, Vec<Op>) {
    let (mut ops, mut punched) = (Vec::new(), Vec::new());
    // MERGE records loop passes into one take (a loop builds up).
    let take_each = how.take_each && how.over != crate::overdub::MERGE;
    let range = midi_range(tm, events, g, how.md);
    for track in tracks {
        let Some(c) = quantized(tm, events, g, how, take_each) else {
            continue;
        };
        let merged = p
            .track(*track)
            .and_then(|t| crate::overdub::over(t, &c, how.over, range, tm));
        // A punch inside a MIDI clip: a new take on it, comped in.
        let take = (merged.is_none() && g.punch.is_some() && how.over == 0)
            .then(|| p.track(*track).and_then(|t| midi_punch_take(t, &c)))
            .flatten();
        match (merged, take) {
            (Some(set), _) => ops.extend(set),
            (None, Some(n)) => punched.push(Op::SetClip { clip: n }),
            (None, None) => ops.push(Op::AddClip {
                track: *track,
                clip: c,
            }),
        }
    }
    (ops, punched)
}

/// `midi_clip` with RECORD QUANTIZE.
fn quantized(
    tm: &TempoMap,
    events: &[(i64, [u8; 3], usize)],
    g: &Geom,
    how: &MidiHow,
    take_each: bool,
) -> Option<Clip> {
    let mut c = midi_clip(tm, events, g, how.md, take_each)?;
    if how.rq > 0.0 {
        crate::notetools::record_quantize(&mut c, how.rq);
    }
    Some(c)
}

/// Whether every note of MIDI clip `c` is on track `t` already (the
/// same key and channel at the same time, in any take of a clip): the
/// take reached the project (a stop and an autosave before the crash).
pub fn midi_in_track(t: &Track, c: &Clip) -> bool {
    let ClipData::Midi { takes, .. } = &c.data else {
        return false;
    };
    let mut have: Vec<(f64, u8, u8)> = Vec::new();
    for x in &t.clips {
        if let ClipData::Midi { takes: xt, .. } = &x.data {
            for tk in xt {
                have.extend(tk.notes.iter().map(|n| (x.start + n.0, n.2, n.ch())));
            }
        }
    }
    takes.iter().flat_map(|tk| tk.notes.iter()).all(|n| {
        let at = c.start + n.0;
        have.iter()
            .any(|h| (h.0 - at).abs() < 1e-6 && h.1 == n.2 && h.2 == n.ch())
    })
}

/// The MIDI offer key: the events file and the track.
fn midi_key(file: &str, track: u32) -> String {
    format!("{file}#{track}")
}

/// The geometry of a MIDI recording to recover: a punch on the fly is
/// worked out from its punches, as the stop does.
fn midi_geom(tm: &TempoMap, e: &Entry, m: &JMidi, r: &MidiRead) -> Geom {
    let mut g = e.geom.clone();
    if m.fly && g.punch.is_none() {
        g.punch = fly_punch(tm, &r.punches);
    }
    g
}

fn how_of(e: &Entry, m: &JMidi) -> MidiHow {
    MidiHow {
        md: m.md,
        rq: m.rq,
        over: m.over,
        take_each: e.take_each,
    }
}

/// The MIDI takes of entry `e` that `p` does not have.
fn midi_offers(dir: &Path, p: &Project, e: &Entry) -> Vec<Offer> {
    let Some(m) = &e.midi else { return Vec::new() };
    let r = read_midi(&dir.join(&m.file));
    if r.events.is_empty() {
        return Vec::new();
    }
    let rate = e.rate.max(1);
    let tm = TempoMap::new(&p.time, rate);
    let g = midi_geom(&tm, e, m, &r);
    let how = how_of(e, m);
    let take_each = how.take_each && how.over != crate::overdub::MERGE;
    let Some(c) = quantized(&tm, &r.events, &g, &how, take_each) else {
        return Vec::new();
    };
    let ClipData::Midi { len, takes, .. } = &c.data else {
        return Vec::new();
    };
    let notes = takes.iter().map(|t| t.notes.len()).sum();
    let (a, b) = (tm.beat_to_sample(c.start), tm.beat_to_sample(c.start + len));
    let mut out = Vec::new();
    for t in &m.tracks {
        let now = p.track(t.track).filter(|x| x.kind == TrackKind::Instrument);
        if now.is_some_and(|x| midi_in_track(x, &c)) {
            continue;
        }
        out.push(Offer {
            entry: e.id.clone(),
            file: midi_key(&m.file, t.track),
            track: t.track,
            track_name: now
                .map(|x| x.name.clone())
                .unwrap_or_else(|| t.name.clone()),
            new_track: now.is_none(),
            secs: (b - a).max(0.0) / rate as f64,
            at_secs: a.max(0.0) / rate as f64,
            when: e.when,
            cut: !e.ended,
            midi: true,
            notes,
        });
    }
    out
}

/// Recover the MIDI take `key` of entry `e` into `q`: its Ops (applied
/// to `q` as they are made).
fn recover_midi(dir: &Path, q: &mut Project, e: &Entry, key: &str) -> Result<Vec<Op>, String> {
    // On a copy: a take that cannot be placed leaves nothing behind.
    let mut w = q.clone();
    let ops = midi_into(dir, &mut w, e, key)?;
    *q = w;
    Ok(ops)
}

fn midi_into(dir: &Path, q: &mut Project, e: &Entry, key: &str) -> Result<Vec<Op>, String> {
    let m = e.midi.as_ref().ok_or("not in the journal")?;
    let jt = m
        .tracks
        .iter()
        .find(|t| midi_key(&m.file, t.track) == key)
        .ok_or("not in the journal")?;
    let r = read_midi(&dir.join(&m.file));
    let tm = TempoMap::new(&q.time, e.rate.max(1));
    let g = midi_geom(&tm, e, m, &r);
    let mut ops = Vec::new();
    let track = match q
        .track(jt.track)
        .filter(|x| x.kind == TrackKind::Instrument)
    {
        Some(x) => x.id,
        None => {
            let add = Op::AddTrack {
                kind: TrackKind::Instrument,
                name: jt.name.clone(),
                plugin: jt.plugin.clone(),
                index: None,
            };
            crate::ops::apply(q, &add)?;
            ops.push(add);
            q.tracks.iter().map(|x| x.id).max().ok_or("no track")?
        }
    };
    let (o, punched) = midi_ops(q, &tm, &r.events, &g, &[track], &how_of(e, m));
    if o.is_empty() && punched.is_empty() {
        return Err("no notes inside the range recorded".into());
    }
    for op in o.into_iter().chain(punched) {
        let op = match op {
            Op::AddClip { track, mut clip } => match q
                .track(track)
                .and_then(|x| x.clips.iter().find(|c| (c.start - clip.start).abs() < 1e-6))
                .and_then(|old| stack_take(old, &clip))
            {
                Some(c) => Op::SetClip { clip: c },
                None => {
                    if let Some(x) = q.track(track) {
                        clip.name = next_take_name(x);
                    }
                    Op::AddClip { track, clip }
                }
            },
            other => other,
        };
        crate::ops::apply(q, &op)?;
        ops.push(op);
    }
    Ok(ops)
}

fn change(dir: &Path, f: impl FnOnce(&mut Journal)) -> Result<(), String> {
    let mut j = load(dir);
    let was = j.clone();
    f(&mut j);
    if j == was {
        return Ok(());
    }
    save(dir, &j)
}

/// A recording starts: its entry is written.
pub fn begin(dir: &Path, e: Entry) -> Result<(), String> {
    change(dir, |j| {
        j.entries.retain(|x| x.id != e.id);
        j.entries.push(e);
    })
}

/// Change the entry `id` (where it began, a loop pass, the end).
pub fn update(dir: &Path, id: &str, f: impl FnOnce(&mut Entry)) -> Result<(), String> {
    change(dir, |j| {
        if let Some(e) = j.entries.iter_mut().find(|e| e.id == id) {
            f(e);
        }
    })
}

/// Forget the entries `ids` (discarded, or recovered).
pub fn forget(dir: &Path, ids: &[String]) -> Result<(), String> {
    change(dir, |j| j.entries.retain(|e| !ids.contains(&e.id)))
}

/// After a save of the project file: this engine's ended recordings are
/// in it, or were decided against.
pub fn saved(dir: &Path) -> Result<(), String> {
    let me = session();
    change(dir, |j| j.entries.retain(|e| !(e.ended && e.session == me)))
}

// The engine writes the journal on a thread of its own, in order: a
// recording starts at once, whatever the disk is doing (a synced write
// can take a while on a busy disk).
type Job = Box<dyn FnOnce() + Send>;

fn queue() -> &'static std::sync::Mutex<Option<std::sync::mpsc::Sender<Job>>> {
    static Q: std::sync::OnceLock<std::sync::Mutex<Option<std::sync::mpsc::Sender<Job>>>> =
        std::sync::OnceLock::new();
    Q.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let ok = std::thread::Builder::new()
            .name("nirudaw-journal".into())
            .spawn(move || {
                for job in rx {
                    job();
                }
            })
            .is_ok();
        std::sync::Mutex::new(ok.then_some(tx))
    })
}

/// Run `job` on the journal's thread (at once when there is none).
fn post(job: Job) {
    let tx = queue().lock().ok().and_then(|q| q.clone());
    match tx {
        Some(tx) => {
            if let Err(e) = tx.send(job) {
                (e.0)();
            }
        }
        None => job(),
    }
}

/// Wait until every change posted so far is on the disk.
pub fn flush() {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    post(Box::new(move || {
        let _ = tx.send(());
    }));
    let _ = rx.recv_timeout(std::time::Duration::from_secs(10));
}

fn logged(what: &str, r: Result<(), String>) {
    if let Err(e) = r {
        eprintln!("nirudaw engine: record journal ({what}): {e}");
    }
}

/// `begin` on the journal's thread.
pub fn begin_later(dir: &Path, e: Entry) {
    let dir = dir.to_path_buf();
    post(Box::new(move || logged("begin", begin(&dir, e))));
}

/// `update` on the journal's thread.
pub fn update_later(dir: &Path, id: &str, f: impl FnOnce(&mut Entry) + Send + 'static) {
    let (dir, id) = (dir.to_path_buf(), id.to_string());
    post(Box::new(move || logged("update", update(&dir, &id, f))));
}

/// `forget` on the journal's thread.
pub fn forget_later(dir: &Path, ids: Vec<String>) {
    let dir = dir.to_path_buf();
    post(Box::new(move || logged("forget", forget(&dir, &ids))));
}

/// `saved` on the journal's thread.
pub fn saved_later(dir: &Path) {
    let dir = dir.to_path_buf();
    post(Box::new(move || logged("save", saved(&dir))));
}

/// Whether the project plays or keeps `file` anywhere.
fn uses(p: &Project, file: &str) -> bool {
    crate::taketools::project_uses(p, file)
}

/// The frames a recording's file holds (to the last whole frame on the
/// disk, whatever its header says). `fix`: a header that says less (a
/// crash between its updates) or more is repaired.
pub fn file_frames(path: &Path, fix: bool) -> Result<u64, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut head = [0u8; 4096];
    let n = f.read(&mut head).map_err(|e| e.to_string())?;
    let h = parse_head(&head[..n])?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    drop(f);
    let frame = 4 * h.channels.max(1) as u64;
    let avail = len.saturating_sub(h.data_at) / frame * frame;
    if fix && h.data_len != avail {
        repair(path, h, avail)?;
    }
    Ok(avail / frame)
}

/// The takes of the journal in `dir` that `p` does not use (files that
/// are gone, or empty, are not offered). Entries with nothing left to
/// offer are dropped from the journal.
pub fn offers(dir: &Path, p: &Project) -> Vec<Offer> {
    flush();
    let mut j = load(dir);
    let me = session();
    let mut out = Vec::new();
    let mut spent = Vec::new();
    for e in &j.entries {
        // This engine's own takes are in its project (or were undone):
        // only an engine that is gone leaves takes to recover.
        if e.session == me {
            continue;
        }
        // 1.21: the MIDI takes.
        let mids = midi_offers(dir, p, e);
        let mut any = !mids.is_empty();
        out.extend(mids);
        for t in &e.tracks {
            if uses(p, &t.file) {
                continue;
            }
            let Ok(n) = file_frames(&dir.join(&t.file), false) else {
                continue;
            };
            if n == 0 {
                continue;
            }
            any = true;
            let rate = e.rate.max(1) as f64;
            let at = (e.geom.cue.unwrap_or(e.geom.start) - t.d).max(0) as f64 / rate;
            out.push(Offer {
                entry: e.id.clone(),
                file: t.file.clone(),
                track: t.track,
                track_name: p
                    .track(t.track)
                    .map(|x| x.name.clone())
                    .unwrap_or_else(|| t.name.clone()),
                new_track: p.track(t.track).is_none_or(|x| x.kind != TrackKind::Audio),
                secs: n as f64 / rate,
                at_secs: at,
                when: e.when,
                cut: !e.ended,
                ..Default::default()
            });
        }
        if !any {
            spent.push(e.id.clone());
        }
    }
    if !spent.is_empty() {
        j.entries.retain(|e| !spent.contains(&e.id));
        let _ = save(dir, &j);
    }
    out
}

/// The clip a recording of `n` frames in `rel` makes: loop passes as
/// takes (`take_each`: every pass, else the last), else a straight take
/// whose file frame 0 played at `g.start - d`, starting at the cue and
/// trimmed to the punch range.
pub fn clip_of(
    tm: &TempoMap,
    rel: &str,
    n: u64,
    g: &Geom,
    d: i64,
    take_each: bool,
) -> Option<Clip> {
    let clip = |start: f64, frames: u64, takes: Vec<AudioTake>| Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: "rec".into(),
        mute: false,
        take: takes.len().saturating_sub(1),
        data: ClipData::Audio {
            frames,
            takes,
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    };
    if let (Some((ls, le)), false) = (g.loop_range, g.looped.is_empty()) {
        let l = (le - ls).max(1) as u64;
        // Pass k starts (at the loop start) at file frame looped[k-1]; the
        // first pass counts when it began at the loop start.
        let mut starts: Vec<u64> = Vec::new();
        // (With handles the take began at the cue, not the count-in.)
        if g.cue.unwrap_or(g.start) <= ls {
            starts.push((ls - g.start) as u64);
        }
        starts.extend(g.looped.iter().copied());
        let mut takes: Vec<AudioTake> = starts
            .iter()
            .map(|s| s + d.max(0) as u64)
            .filter(|s| s + l <= n)
            .map(|src| AudioTake {
                file: rel.to_string(),
                src,
            })
            .collect();
        if !take_each && takes.len() > 1 {
            takes = takes.split_off(takes.len() - 1);
        }
        if !takes.is_empty() {
            return Some(clip(tm.sample_to_beat(ls as f64), l, takes));
        }
    }
    // A straight take: file frame 0 was played at timeline sample start - d.
    let mut cs = g.start - d;
    let mut src = 0u64;
    let mut frames = n as i64;
    if cs < 0 {
        src = (-cs) as u64;
        frames += cs;
        cs = 0;
    }
    // FROM CURSOR: the clip starts at the cue; the count-in before it
    // stays in the file as a handle (drag the left edge out to use it).
    // Without a cue (1.5.1) the clip starts where recording started: what
    // the round trip brought in before it is a handle too, never a part of
    // the clip before the cursor.
    if let Some(cue) = Some(g.cue.unwrap_or(g.start)).filter(|c| *c > cs) {
        let d = (cue - cs).min(frames);
        src += d as u64;
        frames -= d;
        cs += d;
        if frames <= 0 {
            return None;
        }
    }
    if let Some((pa, pb)) = g.punch {
        let (ps, pe) = (
            tm.beat_to_sample(pa).round() as i64,
            tm.beat_to_sample(pb).round() as i64,
        );
        let s = cs.max(ps);
        let e = (cs + frames).min(pe);
        if e <= s {
            return None;
        }
        src += (s - cs) as u64;
        frames = e - s;
        cs = s;
    }
    if frames <= 0 {
        return None;
    }
    let takes = vec![AudioTake {
        file: rel.to_string(),
        src,
    }];
    Some(clip(tm.sample_to_beat(cs as f64), frames as u64, takes))
}

/// `old` with the takes of `new` added on top (the new one chosen), when
/// both are audio or both MIDI; None otherwise.
pub fn stack_take(old: &Clip, new: &Clip) -> Option<Clip> {
    let mut c = old.clone();
    match (&mut c.data, &new.data) {
        (
            ClipData::Audio { frames, takes, .. },
            ClipData::Audio {
                frames: nf,
                takes: nt,
                ..
            },
        ) => {
            *frames = (*frames).max(*nf);
            takes.extend(nt.iter().cloned());
            c.take = takes.len().saturating_sub(1);
        }
        (
            ClipData::Midi { len, takes, .. },
            ClipData::Midi {
                len: nl, takes: nt, ..
            },
        ) => {
            *len = len.max(*nl);
            takes.extend(nt.iter().cloned());
            c.take = takes.len().saturating_sub(1);
        }
        _ => return None,
    }
    Some(c)
}

/// What recovering gives: the Ops (one undo step), the takes placed, and
/// what could not be (in words).
#[derive(Debug, Default)]
pub struct Recovered {
    pub ops: Vec<Op>,
    pub placed: usize,
    pub problems: Vec<String>,
}

/// The Ops that put the takes `picks` ((entry, file)) of the journal in
/// `dir` into `p` where they were recorded: on their track (a new audio
/// track with the old name when it is gone), as a take of a clip that
/// starts at the same place, else as a new clip named like a take.
/// Headers a crash left short are repaired first.
pub fn recover_ops(dir: &Path, p: &Project, picks: &[(String, String)]) -> Recovered {
    flush();
    let j = load(dir);
    let mut q = p.clone();
    let mut out = Recovered::default();
    for (id, file) in picks {
        let Some(e) = j.entries.iter().find(|e| &e.id == id) else {
            out.problems.push(format!("{file}: not in the journal"));
            continue;
        };
        // 1.21: a MIDI take.
        if e.midi
            .as_ref()
            .is_some_and(|m| file.starts_with(&format!("{}#", m.file)))
        {
            match recover_midi(dir, &mut q, e, file) {
                Ok(ops) => {
                    out.ops.extend(ops);
                    out.placed += 1;
                }
                Err(err) => out.problems.push(format!("MIDI {err}")),
            }
            continue;
        }
        let Some(t) = e.tracks.iter().find(|t| &t.file == file) else {
            out.problems.push(format!("{file}: not in the journal"));
            continue;
        };
        if uses(&q, file) {
            continue;
        }
        let n = match file_frames(&dir.join(file), true) {
            Ok(n) if n > 0 => n,
            Ok(_) => {
                out.problems.push(format!("{file}: empty"));
                continue;
            }
            Err(err) => {
                out.problems.push(err);
                continue;
            }
        };
        let tm = TempoMap::new(&q.time, e.rate.max(1));
        let Some(mut clip) = clip_of(&tm, file, n, &e.geom, t.d, e.take_each) else {
            out.problems
                .push(format!("{file}: nothing inside the range recorded"));
            continue;
        };
        let mut ops = Vec::new();
        let track = match q.track(t.track).filter(|x| x.kind == TrackKind::Audio) {
            Some(x) => x.id,
            None => {
                let add = Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: t.name.clone(),
                    plugin: None,
                    index: None,
                };
                if let Err(err) = crate::ops::apply(&mut q, &add) {
                    out.problems.push(format!("{file}: {err}"));
                    continue;
                }
                ops.push(add);
                match q.tracks.iter().map(|x| x.id).max() {
                    Some(id) => id,
                    None => continue,
                }
            }
        };
        let op = match q
            .track(track)
            .and_then(|x| x.clips.iter().find(|c| (c.start - clip.start).abs() < 1e-6))
            .and_then(|old| stack_take(old, &clip))
        {
            Some(c) => Op::SetClip { clip: c },
            None => {
                if let Some(x) = q.track(track) {
                    clip.name = next_take_name(x);
                }
                Op::AddClip { track, clip }
            }
        };
        if let Err(err) = crate::ops::apply(&mut q, &op) {
            out.problems.push(format!("{file}: {err}"));
            continue;
        }
        ops.push(op);
        out.ops.extend(ops);
        out.placed += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::media::{float_header, Media, StreamWriter};
    use crate::model::TrackKind;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nirudaw-recj-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("media")).unwrap();
        d
    }

    /// A project with an audio track VOX (id returned).
    fn project() -> (Project, u32) {
        let mut p = Project::new("T");
        crate::ops::apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: "VOX".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let id = p.tracks.iter().find(|t| t.name == "VOX").unwrap().id;
        (p, id)
    }

    /// A crashed take: a float WAV with `frames` of audio whose header
    /// says only `said` (the header is written every few seconds).
    fn crashed_wav(path: &Path, frames: u64, said: u64) {
        let mut b = float_header(1, 48000, said * 4).to_vec();
        for i in 0..frames {
            b.extend_from_slice(&((i % 100) as f32 / 100.0).to_le_bytes());
        }
        // Half a frame the crash cut.
        b.extend_from_slice(&[1, 2]);
        std::fs::write(path, b).unwrap();
    }

    fn entry(id: &str, session: &str, track: u32, file: &str, ended: bool) -> Entry {
        Entry {
            id: id.into(),
            session: session.into(),
            when: 1,
            rate: 48000,
            geom: Geom {
                start: 96_000,
                cue: Some(96_000),
                ..Default::default()
            },
            take_each: false,
            started: true,
            ended,
            tracks: vec![JTrack {
                track,
                name: "VOX".into(),
                file: file.into(),
                channels: 1,
                d: 480,
            }],
            midi: None,
        }
    }

    #[test]
    fn the_journal_is_written_changed_and_a_save_drops_only_this_engines_ended_takes() {
        let d = tmp("save");
        let me = session();
        begin(&d, entry("a", me, 2, "media/a.wav", false)).unwrap();
        begin(&d, entry("b", "gone-1", 2, "media/b.wav", true)).unwrap();
        update(&d, "a", |e| e.geom.looped.push(7)).unwrap();
        assert_eq!(load(&d).entries[0].geom.looped, vec![7]);
        // A recording going on survives a save.
        saved(&d).unwrap();
        assert_eq!(load(&d).entries.len(), 2);
        update(&d, "a", |e| e.ended = true).unwrap();
        saved(&d).unwrap();
        let j = load(&d);
        assert_eq!(j.entries.len(), 1, "{j:?}");
        assert_eq!(j.entries[0].id, "b", "another engine's take stays");
        forget(&d, &["b".into()]).unwrap();
        assert!(!d.join(FILE).exists(), "an empty journal is no file");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_crashed_take_is_offered_repaired_and_placed_where_it_was_recorded() {
        let d = tmp("crash");
        let (p, vox) = project();
        // 2 s were written, the header says 1 s (the crash came between
        // two header updates).
        crashed_wav(&d.join("media/VOX-1.wav"), 96_000, 48_000);
        begin(
            &d,
            entry("gone-1-3", "gone-1", vox, "media/VOX-1.wav", false),
        )
        .unwrap();
        // A take the project has already is not offered.
        std::fs::write(d.join("media/old.wav"), float_header(1, 48000, 0)).unwrap();
        let o = offers(&d, &p);
        assert_eq!(o.len(), 1, "{o:?}");
        assert_eq!(o[0].track, vox);
        assert!(o[0].cut);
        assert!(
            (o[0].secs - 2.0).abs() < 1e-6,
            "the whole file counts: {}",
            o[0].secs
        );
        // From the cue (beat 4 at 120 BPM) less the 480 samples of delay.
        assert!((o[0].at_secs - (96_000.0 - 480.0) / 48_000.0).abs() < 1e-6);
        let r = recover_ops(&d, &p, &[(o[0].entry.clone(), o[0].file.clone())]);
        assert_eq!(r.placed, 1, "{:?}", r.problems);
        assert_eq!(r.ops.len(), 1);
        let mut q = p.clone();
        crate::ops::apply(&mut q, &Op::Batch { ops: r.ops }).unwrap();
        let c = &q.track(vox).unwrap().clips[0];
        // Where a stop would have put it: the clip starts at the cue
        // (beat 4); the 480 samples before it are a handle.
        assert!((c.start - 4.0).abs() < 1e-9, "start {}", c.start);
        let ClipData::Audio { frames, takes, .. } = &c.data else {
            panic!()
        };
        assert_eq!(takes[0].src, 480);
        assert_eq!(*frames, 96_000 - 480);
        assert_eq!(c.name, "VOX T1");
        // The header was repaired: the file reads whole.
        let m = Media::open(&d.join("media/VOX-1.wav")).unwrap();
        assert_eq!(m.frames, 96_000);
        // Now used, nothing is offered and the entry goes.
        assert!(offers(&d, &q).is_empty());
        assert!(!d.join(FILE).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_take_at_a_clips_start_stacks_and_a_deleted_track_comes_back() {
        let d = tmp("stack");
        let (p, vox) = project();
        crashed_wav(&d.join("media/a.wav"), 48_000, 48_000);
        crashed_wav(&d.join("media/b.wav"), 48_000, 0);
        begin(&d, entry("x-1", "x", vox, "media/a.wav", true)).unwrap();
        // The same place again (Shift+E), on a track deleted since.
        let mut e = entry("x-2", "x", 99, "media/b.wav", true);
        e.tracks[0].name = "GTR".into();
        begin(&d, e).unwrap();
        let mut e3 = entry("x-3", "x", vox, "media/c.wav", true);
        e3.geom.start = 0;
        e3.geom.cue = None;
        begin(&d, e3).unwrap();
        crashed_wav(&d.join("media/c.wav"), 48_000, 48_000);
        let o = offers(&d, &p);
        assert_eq!(o.len(), 3);
        assert!(o.iter().any(|x| x.new_track && x.track_name == "GTR"));
        let picks: Vec<(String, String)> = o
            .iter()
            .map(|x| (x.entry.clone(), x.file.clone()))
            .collect();
        let r = recover_ops(&d, &p, &picks);
        assert_eq!(r.placed, 3, "{:?}", r.problems);
        let mut q = p.clone();
        crate::ops::apply(&mut q, &Op::Batch { ops: r.ops }).unwrap();
        let gtr = q.tracks.iter().find(|t| t.name == "GTR").expect("GTR back");
        assert_eq!(gtr.kind, TrackKind::Audio);
        assert_eq!(gtr.clips.len(), 1);
        assert_eq!(q.track(vox).unwrap().clips.len(), 2);
        // A second recording at beat 4 on VOX joins the clip as a take.
        let mut e4 = entry("x-4", "x", vox, "media/d.wav", true);
        e4.geom.start = 96_000;
        begin(&d, e4).unwrap();
        crashed_wav(&d.join("media/d.wav"), 48_000, 48_000);
        let r = recover_ops(&d, &q, &[("x-4".into(), "media/d.wav".into())]);
        assert!(matches!(r.ops[..], [Op::SetClip { .. }]), "{:?}", r.ops);
        let _ = std::fs::remove_dir_all(&d);
    }

    // 1.21 recover: MIDI takes.

    /// A project with an instrument track SYNTH (id returned).
    fn synth_project() -> (Project, u32) {
        let mut p = Project::new("T");
        crate::ops::apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "SYNTH".into(),
                plugin: Some("nirusynth".into()),
                index: None,
            },
        )
        .unwrap();
        let id = p.tracks.iter().find(|t| t.name == "SYNTH").unwrap().id;
        (p, id)
    }

    fn midi_entry(id: &str, track: u32, over: u8, ended: bool) -> Entry {
        Entry {
            id: id.into(),
            session: "gone-7".into(),
            when: 1,
            rate: 48000,
            geom: Geom {
                start: 96_000,
                ..Default::default()
            },
            started: true,
            ended,
            midi: Some(JMidi {
                file: midi_file(id),
                tracks: vec![JMidiTrack {
                    track,
                    name: "SYNTH".into(),
                    plugin: Some("nirusynth".into()),
                }],
                md: 0,
                over,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// Two notes from beat 4 (120 BPM, 48 kHz: 24000 samples a beat), a
    /// controller and a bend between, and a line the crash cut short.
    fn played(d: &Path, id: &str) {
        let ev = [
            (96_000, [0x90, 60, 100], 0),
            (108_000, [0xB0, 1, 64], 0),
            (110_000, [0xE0, 0, 80], 0),
            (120_000, [0x80, 60, 0], 0),
            (120_000, [0x90, 64, 90], 0),
            (132_000, [0x80, 64, 0], 0),
        ];
        append(d, &midi_file(id), &midi_lines(&ev[..3], &[])).unwrap();
        append(d, &midi_file(id), &midi_lines(&ev[3..], &[])).unwrap();
        append(d, &midi_file(id), "e 140000 0 14").unwrap();
    }

    #[test]
    fn midi_journal_lines_read_back_and_a_cut_line_is_left_out() {
        let d = tmp("midilines");
        let ev = vec![(5i64, [0x90u8, 60, 1], 0usize), (-3, [0xC0, 7, 0], 2)];
        let pu = vec![(9i64, true, 1usize)];
        let rel = midi_file("a b/c");
        assert_eq!(rel, "recjournal/a_b_c.midi");
        append(&d, &rel, &midi_lines(&ev, &pu)).unwrap();
        append(&d, &rel, "e 7 0 144 6").unwrap();
        let r = read_midi(&d.join(&rel));
        assert_eq!(r.events, ev);
        assert_eq!(r.punches, pu);
        assert_eq!(
            read_midi(&d.join("recjournal/none.midi")),
            MidiRead::default()
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_crashed_midi_take_is_offered_and_placed_where_it_was_played() {
        let d = tmp("midi");
        let (p, synth) = synth_project();
        begin(
            &d,
            midi_entry("gone-7-1", synth, crate::overdub::NEW, false),
        )
        .unwrap();
        played(&d, "gone-7-1");
        let o = offers(&d, &p);
        assert_eq!(o.len(), 1, "{o:?}");
        assert!(o[0].midi && o[0].cut && !o[0].new_track);
        assert_eq!(o[0].notes, 2);
        assert_eq!(o[0].file, format!("recjournal/gone-7-1.midi#{synth}"));
        // Bar 2 to bar 3: 2 s long, at 2 s.
        assert!((o[0].secs - 2.0).abs() < 1e-9 && (o[0].at_secs - 2.0).abs() < 1e-9);
        let r = recover_ops(&d, &p, &[(o[0].entry.clone(), o[0].file.clone())]);
        assert_eq!(r.placed, 1, "{:?}", r.problems);
        let mut q = p.clone();
        crate::ops::apply(&mut q, &Op::Batch { ops: r.ops }).unwrap();
        let c = &q.track(synth).unwrap().clips[0];
        assert_eq!(c.name, "SYNTH T1");
        assert!((c.start - 4.0).abs() < 1e-9, "{}", c.start);
        let m = c.midi().unwrap();
        let notes: Vec<(f64, f64, u8)> = m.notes.iter().map(|n| (n.0, n.1, n.2)).collect();
        assert_eq!(notes, [(0.0, 1.0, 60), (1.0, 0.5, 64)]);
        assert!(m.cc.iter().any(|l| l.cc == 1), "the mod wheel");
        assert!(
            m.cc.iter().any(|l| l.cc == crate::model::CC_PITCHBEND),
            "the bend"
        );
        // In the project now: not offered again, the entry and its file go.
        assert!(offers(&d, &q).is_empty());
        assert!(!d.join(FILE).exists());
        assert!(!d.join(MIDI_DIR).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_midi_take_on_a_deleted_track_comes_back_and_merge_overdubs() {
        let d = tmp("midimerge");
        let (p, synth) = synth_project();
        // The track is gone: a new instrument track with its instrument.
        begin(&d, midi_entry("g-1", 77, crate::overdub::NEW, true)).unwrap();
        played(&d, "g-1");
        let o = offers(&d, &p);
        assert!(o[0].new_track && o[0].track_name == "SYNTH", "{o:?}");
        let r = recover_ops(&d, &p, &[(o[0].entry.clone(), o[0].file.clone())]);
        assert_eq!(r.placed, 1, "{:?}", r.problems);
        let mut q = p.clone();
        crate::ops::apply(&mut q, &Op::Batch { ops: r.ops }).unwrap();
        let back: Vec<&Track> = q
            .tracks
            .iter()
            .map(|t| &**t)
            .filter(|t| t.name == "SYNTH")
            .collect();
        assert_eq!(back.len(), 2);
        assert!(back[1]
            .instrument
            .as_ref()
            .is_some_and(|s| s.plugin == "nirusynth"));
        assert_eq!(back[1].clips.len(), 1);
        // MERGE (overdub) onto a clip there: the notes join it.
        let mut m = p.clone();
        crate::ops::apply(
            &mut m,
            &Op::AddClip {
                track: synth,
                clip: Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: 0,
                    start: 4.0,
                    name: "old".into(),
                    mute: false,
                    take: 0,
                    data: ClipData::Midi {
                        len: 4.0,
                        looped: None,
                        takes: vec![MidiTake {
                            notes: vec![crate::model::Note(2.0, 1.0, 48, 100, 0)],
                            cc: vec![],
                        }],
                    },
                },
            },
        )
        .unwrap();
        begin(&d, midi_entry("g-2", synth, crate::overdub::MERGE, false)).unwrap();
        played(&d, "g-2");
        let o = offers(&d, &m);
        let o = o.iter().find(|x| x.entry == "g-2").unwrap();
        let r = recover_ops(&d, &m, &[(o.entry.clone(), o.file.clone())]);
        assert_eq!(r.placed, 1, "{:?}", r.problems);
        crate::ops::apply(&mut m, &Op::Batch { ops: r.ops }).unwrap();
        let t = m.track(synth).unwrap();
        assert_eq!(t.clips.len(), 1, "merged into the clip");
        let keys: Vec<u8> = t.clips[0]
            .midi()
            .unwrap()
            .notes
            .iter()
            .map(|n| n.2)
            .collect();
        assert_eq!(keys, [60, 64, 48]);
        assert!(
            offers(&d, &m).iter().all(|x| x.entry != "g-2"),
            "merged: in the project"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn midi_loop_passes_become_takes_and_a_punch_on_the_fly_trims() {
        let d = tmp("midiloop");
        let (p, synth) = synth_project();
        // A loop from beat 4 to 8, two passes: a take each.
        let mut e = midi_entry("l-1", synth, crate::overdub::NEW, false);
        e.take_each = true;
        e.geom.loop_range = Some((96_000, 192_000));
        e.geom.looped = vec![96_000];
        begin(&d, e).unwrap();
        let ev = [
            (100_000, [0x90, 60, 100], 0),
            (110_000, [0x80, 60, 0], 0),
            (200_000, [0x90, 62, 100], 1),
            (210_000, [0x80, 62, 0], 1),
        ];
        append(&d, &midi_file("l-1"), &midi_lines(&ev, &[])).unwrap();
        let o = offers(&d, &p);
        let r = recover_ops(&d, &p, &[(o[0].entry.clone(), o[0].file.clone())]);
        let mut q = p.clone();
        crate::ops::apply(&mut q, &Op::Batch { ops: r.ops }).unwrap();
        let c = &q.track(synth).unwrap().clips[0];
        let ClipData::Midi { takes, len, .. } = &c.data else {
            panic!()
        };
        assert_eq!((c.start, *len, takes.len()), (4.0, 4.0, 2));
        assert_eq!(takes[1].notes[0].2, 62);
        // REC while playing: only what was punched in counts.
        let mut e = midi_entry("f-1", synth, crate::overdub::NEW, false);
        e.midi.as_mut().unwrap().fly = true;
        begin(&d, e).unwrap();
        let ev = [
            (96_000, [0x90, 60, 100], 0),
            (100_000, [0x80, 60, 0], 0),
            (150_000, [0x90, 67, 100], 0),
            (160_000, [0x80, 67, 0], 0),
        ];
        let pu = [(144_000, true, 0), (168_000, false, 0)];
        append(&d, &midi_file("f-1"), &midi_lines(&ev, &pu)).unwrap();
        let o = offers(&d, &p);
        let o = o.iter().find(|x| x.entry == "f-1").unwrap();
        assert_eq!(o.notes, 1);
        let r = recover_ops(&d, &p, &[(o.entry.clone(), o.file.clone())]);
        let mut q = p.clone();
        crate::ops::apply(&mut q, &Op::Batch { ops: r.ops }).unwrap();
        let c = &q.track(synth).unwrap().clips[0];
        assert!((c.start - 6.0).abs() < 1e-9, "{}", c.start);
        assert_eq!(c.midi().unwrap().notes[0].2, 67);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_second_copy_is_the_same_file_and_a_failing_one_never_stops_the_take() {
        let d = tmp("second");
        let main = d.join("media/take.wav");
        let copy = d.join("copy/P/media/take.wav");
        let (mut w, mut tap) =
            StreamWriter::create_with_copy(&main, 2, 48000, 4.0, Some(&copy)).unwrap();
        let l: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.01).sin()).collect();
        let r: Vec<f32> = l.iter().map(|v| -v * 0.5).collect();
        for _ in 0..20 {
            tap.push(&l, &r);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let h = w.take_second_thread();
        assert!(w.second_error().is_none());
        assert_eq!(w.finish().unwrap(), 96_000);
        StreamWriter::wait_second(h);
        let a = std::fs::read(&main).unwrap();
        let b = std::fs::read(&copy).unwrap();
        assert_eq!(a.len(), 44 + 96_000 * 8);
        assert!(a == b, "the second copy is bit-identical");
        // A second copy that cannot be made: the take records on.
        let bad = std::path::Path::new("/proc/nirudaw-no/take.wav");
        let (mut w, mut tap) =
            StreamWriter::create_with_copy(&main, 1, 48000, 4.0, Some(bad)).unwrap();
        tap.push(&l, &l);
        let h = w.take_second_thread();
        let errs = w.second_error_handle();
        assert_eq!(w.finish().unwrap(), 4800);
        StreamWriter::wait_second(h);
        assert!(errs.lock().unwrap().is_some(), "said");
        assert_eq!(Media::open(&main).unwrap().frames, 4800);
        let _ = std::fs::remove_dir_all(&d);
    }
}

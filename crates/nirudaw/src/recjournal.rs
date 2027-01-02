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
use crate::engine::media::{parse_head, repair};
use crate::model::{next_take_name, AudioTake, Clip, ClipData, Project, TrackKind};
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
        let mut any = false;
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

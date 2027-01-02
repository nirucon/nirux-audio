//! 1.11.0 proj: several audio files dropped at once (stems from another
//! DAW, a drum multitrack): one new audio track per file, all from the
//! same beat, named from the file names without what they share
//! ("TFO---Album-2027-Side-B-slagverk-261209---0004---Audio---OH L.wav"
//! becomes "OH L"); or, as a sequence, one after another on one track.
//! The whole drop is one undo step (`plan` makes one `Op::Batch`). The
//! files are decoded on a worker thread (`control::import_engine`).
use crate::model::*;
use crate::ops::{apply, Op, TrackField};
use crate::tempo::TempoMap;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where the dropped files go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportMode {
    /// One new audio track per file, all from the same beat (the file
    /// dropped on an empty spot of an audio track goes there).
    #[default]
    Tracks,
    /// One after another on one track.
    Sequence,
}

/// A file in the project's media folder, ready to be placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    /// The file's own name, without its extension.
    pub stem: String,
    /// "media/NAME.wav".
    pub file: String,
    pub frames: u64,
    pub channels: usize,
    /// 1.21: from a lossy file (its format): the clip's LOSSY badge.
    pub lossy: Option<String>,
}

/// The files in name order (natural: "2" before "10").
pub fn sorted(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.sort_by(|a, b| natural(&name_of(a), &name_of(b)));
    paths
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Compare with runs of digits as numbers.
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut n = String::new();
                while let Some(c) = x.peek().copied().filter(char::is_ascii_digit) {
                    n.push(c);
                    x.next();
                }
                let mut m = String::new();
                while let Some(d) = y.peek().copied().filter(char::is_ascii_digit) {
                    m.push(d);
                    y.next();
                }
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let o = n.len().cmp(&m.len()).then(n.cmp(m));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                if c != d {
                    return c.cmp(&d);
                }
                x.next();
                y.next();
            }
        }
    }
}

/// A name's words: (start, end) byte spans between the separators
/// ('-', '_', '.', '+'); a space stays inside a word ("OH L").
fn words(s: &str) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices() {
        let sep = matches!(c, '-' | '_' | '.' | '+');
        match (sep, start) {
            (true, Some(a)) => {
                v.push((a, i));
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(a) = start {
        v.push((a, s.len()));
    }
    // A word of spaces only is no word.
    v.retain(|&(a, b)| !s[a..b].trim().is_empty());
    v
}

/// Track names for files with these stems: what they all share at the
/// start and at the end is left out, word by word, then numbers that
/// only count the files ("0004"), then what they share again ("Audio").
/// One file keeps its whole name; a name that would be empty keeps it
/// too.
pub fn track_names(stems: &[String]) -> Vec<String> {
    if stems.len() < 2 {
        return stems.iter().map(|s| s.trim().to_string()).collect();
    }
    let all: Vec<Vec<(usize, usize)>> = stems.iter().map(|s| words(s)).collect();
    // The words each name keeps: a range of its words.
    let mut keep: Vec<(usize, usize)> = all.iter().map(|w| (0, w.len())).collect();
    let word = |k: usize, i: usize| -> &str {
        let (a, b) = all[k][i];
        stems[k][a..b].trim()
    };
    let numeric = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    loop {
        let before = keep.clone();
        // The same first word everywhere.
        while keep.iter().all(|r| r.1 - r.0 > 1)
            && (1..stems.len()).all(|k| word(k, keep[k].0).eq_ignore_ascii_case(word(0, keep[0].0)))
        {
            for r in keep.iter_mut() {
                r.0 += 1;
            }
        }
        // The same last word everywhere.
        while keep.iter().all(|r| r.1 - r.0 > 1)
            && (1..stems.len())
                .all(|k| word(k, keep[k].1 - 1).eq_ignore_ascii_case(word(0, keep[0].1 - 1)))
        {
            for r in keep.iter_mut() {
                r.1 -= 1;
            }
        }
        // A number first (a file counter) when every name has more.
        if keep
            .iter()
            .enumerate()
            .all(|(k, r)| r.1 - r.0 > 1 && numeric(word(k, r.0)))
        {
            for r in keep.iter_mut() {
                r.0 += 1;
            }
        }
        if keep == before {
            break;
        }
    }
    let names: Vec<String> = stems
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let (a, b) = keep[k];
            if a >= b {
                return s.trim().to_string();
            }
            let name = s[all[k][a].0..all[k][b - 1].1].trim();
            if name.is_empty() {
                s.trim().to_string()
            } else {
                name.to_string()
            }
        })
        .collect();
    // Names that came out all the same tell nothing: the whole names.
    if names.iter().all(|n| n.eq_ignore_ascii_case(&names[0])) {
        return stems.iter().map(|s| s.trim().to_string()).collect();
    }
    names
}

/// An audio clip of `f` at `start`.
fn clip_of(f: &Imported, start: f64) -> Clip {
    Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start: start.max(0.0),
        name: f.stem.clone(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames: f.frames,
            takes: vec![AudioTake {
                file: f.file.clone(),
                src: 0,
            }],
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: AudioExt {
                lossy: f.lossy.clone(),
                ..Default::default()
            },
        },
    }
}

/// The beat `frames` after `beat`.
fn after(tm: &TempoMap, beat: f64, frames: u64) -> f64 {
    tm.sample_to_beat(tm.beat_to_sample(beat) + frames as f64)
}

/// Nothing on track `t` from `a` to `b` (beats).
fn free(t: &Track, tm: &TempoMap, a: f64, b: f64) -> bool {
    !t.clips
        .iter()
        .any(|c| c.start < b - 1e-9 && clip_end(c, tm) > a + 1e-9)
}

/// The input of a new track for a file: mono or stereo as the file.
fn input_of(f: &Imported) -> Input {
    if f.channels >= 2 {
        Input::of(vec![0, 1])
    } else {
        Input::of(vec![0])
    }
}

/// The drop of `files` (in their order) on `track` (None: below the
/// tracks) at `beat`: one Batch, and what the status line says. None
/// when there is nothing to do.
pub fn plan(
    p: &Project,
    tm: &TempoMap,
    files: &[Imported],
    track: Option<u32>,
    beat: f64,
    mode: ImportMode,
) -> Option<(Op, String)> {
    if files.is_empty() {
        return None;
    }
    let beat = beat.max(0.0);
    let names = track_names(&files.iter().map(|f| f.stem.clone()).collect::<Vec<_>>());
    let target = track
        .and_then(|id| p.track(id))
        .filter(|t| t.kind == TrackKind::Audio && !t.x.folder && t.frozen.is_none());
    let mut b = Build {
        q: p.clone(),
        ops: Vec::new(),
        // Where new tracks go: right below the track dropped on (in its
        // folder, or into the folder dropped on), else after the tracks.
        index: track.and_then(|id| p.track_index(id)).map(|i| i + 1),
    };
    let say = match mode {
        ImportMode::Sequence => {
            let id = match target {
                Some(t) => t.id,
                None => b.new_track(&names[0], &files[0])?,
            };
            let mut at = beat;
            for f in files {
                b.push(Op::AddClip {
                    track: id,
                    clip: clip_of(f, at),
                })?;
                at = after(tm, at, f.frames);
            }
            let tname = b.q.track(id).map(|t| t.name.clone()).unwrap_or_default();
            match files {
                // 1.21: one file dropped on a track.
                [f] => format!("{} imported on {tname}", f.stem),
                _ => format!("{} files one after another on {tname}", files.len()),
            }
        }
        ImportMode::Tracks => {
            let mut fresh = 0;
            let mut onto = None;
            for (k, f) in files.iter().enumerate() {
                let fits =
                    k == 0 && target.is_some_and(|t| free(t, tm, beat, after(tm, beat, f.frames)));
                let id = if fits {
                    onto = target.map(|t| t.name.clone());
                    target.map(|t| t.id)?
                } else {
                    // One file: the name the file has.
                    let name = if files.len() == 1 { &f.stem } else { &names[k] };
                    fresh += 1;
                    b.new_track(name, f)?
                };
                b.push(Op::AddClip {
                    track: id,
                    clip: clip_of(f, beat),
                })?;
            }
            let n = files.len();
            let files_w = if n == 1 { "file" } else { "files" };
            let tracks_w = if fresh == 1 {
                "new track"
            } else {
                "new tracks"
            };
            match (onto, fresh) {
                (Some(t), 0) => format!("{n} {files_w} on {t}"),
                (Some(t), _) => format!("{n} {files_w}: on {t} and {fresh} {tracks_w}"),
                (None, _) => format!("{n} {files_w} on {fresh} {tracks_w}"),
            }
        }
    };
    Some((Op::Batch { ops: b.ops }, say))
}

/// The ops of a drop as they are made, applied to a copy as they go
/// (the ids the engine will hand out).
struct Build {
    q: Project,
    ops: Vec<Op>,
    index: Option<usize>,
}

impl Build {
    fn push(&mut self, o: Op) -> Option<()> {
        apply(&mut self.q, &o).ok()?;
        self.ops.push(o);
        Some(())
    }

    /// A new audio track named `name` for file `f`.
    fn new_track(&mut self, name: &str, f: &Imported) -> Option<u32> {
        let before: Vec<u32> = self.q.tracks.iter().map(|t| t.id).collect();
        self.push(Op::AddTrack {
            kind: TrackKind::Audio,
            name: name.to_string(),
            plugin: None,
            index: self.index,
        })?;
        let id = self
            .q
            .tracks
            .iter()
            .map(|t| t.id)
            .find(|i| !before.contains(i))?;
        self.push(Op::SetTrack {
            id,
            field: TrackField::Input(input_of(f)),
        })?;
        if let Some(i) = self.index.as_mut() {
            *i += 1;
        }
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn names_lose_what_the_files_share() {
        let stems = s(&[
            "TFO---Album-2027-Side-B-slagverk-261209---0001---Audio---Kick",
            "TFO---Album-2027-Side-B-slagverk-261209---0002---Audio---Snare",
            "TFO---Album-2027-Side-B-slagverk-261209---0004---Audio---OH L",
            "TFO---Album-2027-Side-B-slagverk-261209---0005---Audio---OH R",
        ]);
        assert_eq!(track_names(&stems), ["Kick", "Snare", "OH L", "OH R"]);
        // A shared end goes too.
        assert_eq!(
            track_names(&s(&["Song_Kick_mix", "Song_Snare_mix"])),
            ["Kick", "Snare"]
        );
        // Names that differ only in a number keep it.
        assert_eq!(track_names(&s(&["Take 1", "Take 2"])), ["Take 1", "Take 2"]);
        assert_eq!(track_names(&s(&["take-1", "take-2"])), ["1", "2"]);
        // Nothing shared: as they are; the same name twice stays whole.
        assert_eq!(track_names(&s(&["bass", "gtr"])), ["bass", "gtr"]);
        assert_eq!(track_names(&s(&["x-a", "x-a"])), ["x-a", "x-a"]);
        // One file keeps its whole name.
        assert_eq!(track_names(&s(&["My-song_01"])), ["My-song_01"]);
        // Natural order.
        let p = sorted(vec!["s-10.wav".into(), "s-2.wav".into(), "S-1.wav".into()]);
        let n: Vec<String> = p.iter().map(|x| x.display().to_string()).collect();
        assert_eq!(n, ["S-1.wav", "s-2.wav", "s-10.wav"]);
    }

    fn f(stem: &str, frames: u64, channels: usize) -> Imported {
        Imported {
            stem: stem.into(),
            file: format!("media/{stem}.wav"),
            frames,
            channels,
            lossy: None,
        }
    }

    fn proj() -> Project {
        let mut p = Project::new("t");
        for (k, n) in ["GTR", "VOX"].iter().enumerate() {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: n.to_string(),
                    plugin: None,
                    index: Some(k),
                },
            )
            .unwrap();
        }
        p
    }

    #[test]
    fn several_files_make_tracks_below_in_one_undo_step() {
        let mut p = proj();
        let tm = TempoMap::new(&p.time, 48_000);
        let gtr = p.tracks[0].id;
        let files = [
            f("kit---Kick", 96_000, 1),
            f("kit---OH L", 96_000, 2),
            f("kit---Snare", 48_000, 1),
        ];
        let (op, say) = plan(&p, &tm, &files, Some(gtr), 4.0, ImportMode::Tracks).unwrap();
        assert_eq!(say, "3 files: on GTR and 2 new tracks");
        let mut h = crate::ops::History::default();
        h.apply(&mut p, &op).unwrap();
        let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["GTR", "OH L", "Snare", "VOX"], "below the track");
        assert_eq!(p.tracks[0].clips[0].start, 4.0);
        assert!(p.tracks[1..3].iter().all(|t| t.clips[0].start == 4.0));
        assert_eq!(p.tracks[1].input.audio, vec![0, 1], "stereo file");
        assert_eq!(p.tracks[2].input.audio, vec![0], "mono file");
        // One undo takes the whole drop back.
        h.undo(&mut p).unwrap();
        assert_eq!(p, proj());
        // The spot is taken: every file on a new track.
        let mut q = proj();
        let (op, _) = plan(&q, &tm, &files[..1], Some(gtr), 0.0, ImportMode::Tracks).unwrap();
        apply(&mut q, &op).unwrap();
        let (op, say) = plan(&q, &tm, &files, Some(gtr), 2.0, ImportMode::Tracks).unwrap();
        assert_eq!(say, "3 files on 3 new tracks");
        apply(&mut q, &op).unwrap();
        assert_eq!(q.tracks.len(), 5);
        assert_eq!(q.tracks[0].clips.len(), 1, "the clip there stays alone");
        // Below the tracks: new tracks at the end, before the busses.
        let mut r = proj();
        apply(
            &mut r,
            &Op::AddTrack {
                kind: TrackKind::Bus,
                name: "VERB".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let (op, say) = plan(&r, &tm, &files, None, 8.0, ImportMode::Tracks).unwrap();
        assert_eq!(say, "3 files on 3 new tracks");
        apply(&mut r, &op).unwrap();
        let names: Vec<&str> = r.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["GTR", "VOX", "Kick", "OH L", "Snare", "VERB"]);
    }

    // 1.21 import
    #[test]
    fn one_file_on_a_track_goes_there_and_a_lossy_one_is_marked() {
        let mut p = proj();
        let tm = TempoMap::new(&p.time, 48_000);
        let vox = p.tracks[1].id;
        let mut mp3 = f("Night Hymn", 24_000, 2);
        mp3.lossy = Some("MP3".into());
        let (op, say) = plan(
            &p,
            &tm,
            &[mp3.clone()],
            Some(vox),
            2.0,
            ImportMode::Sequence,
        )
        .unwrap();
        assert_eq!(say, "Night Hymn imported on VOX");
        apply(&mut p, &op).unwrap();
        let c = &p.tracks[1].clips[0];
        assert_eq!((c.name.as_str(), c.start), ("Night Hymn", 2.0));
        let ClipData::Audio { ext, .. } = &c.data else {
            panic!()
        };
        assert_eq!(ext.lossy.as_deref(), Some("MP3"));
        // Over a clip there too (as an import on a track always did).
        let (op, _) = plan(
            &p,
            &tm,
            &[f("wav", 100, 1)],
            Some(vox),
            2.0,
            ImportMode::Sequence,
        )
        .unwrap();
        apply(&mut p, &op).unwrap();
        assert_eq!(p.tracks[1].clips.len(), 2);
        let ClipData::Audio { ext, .. } = &p.tracks[1].clips[1].data else {
            panic!()
        };
        assert!(ext.lossy.is_none() && ext.is_plain());
        // The badge field is not written for other clips (1.20 projects
        // stay as they were) and reads back.
        let s = serde_json::to_string(&p.tracks[1].clips[1].data).unwrap();
        assert!(!s.contains("lossy"), "{s}");
        let s = serde_json::to_string(&p.tracks[1].clips[0].data).unwrap();
        assert!(s.contains("\"lossy\":\"MP3\""), "{s}");
        let back: ClipData = serde_json::from_str(&s).unwrap();
        assert_eq!(back, p.tracks[1].clips[0].data);
    }

    #[test]
    fn a_sequence_and_a_folder() {
        let mut p = proj();
        let tm = TempoMap::new(&p.time, 48_000);
        let files = [f("a", 48_000, 1), f("b", 24_000, 1), f("c", 10, 1)];
        let vox = p.tracks[1].id;
        let (op, say) = plan(&p, &tm, &files, Some(vox), 1.0, ImportMode::Sequence).unwrap();
        assert_eq!(say, "3 files one after another on VOX");
        apply(&mut p, &op).unwrap();
        let c = &p.tracks[1].clips;
        assert_eq!(c.len(), 3);
        assert!((c[1].start - clip_end(&c[0], &tm)).abs() < 1e-9);
        assert!((c[2].start - clip_end(&c[1], &tm)).abs() < 1e-9);
        // Dropped on a track in a folder: the new tracks join it.
        let mut q = proj();
        let ids: Vec<u32> = q.tracks.iter().map(|t| t.id).collect();
        apply(
            &mut q,
            &Op::NewFolder {
                ids: ids.clone(),
                name: "BAND".into(),
                index: None,
            },
        )
        .unwrap();
        let folder = q.tracks.iter().find(|t| t.x.folder).unwrap().id;
        let (op, _) = plan(&q, &tm, &files[..2], Some(ids[0]), 0.0, ImportMode::Tracks).unwrap();
        apply(&mut q, &op).unwrap();
        let b = q.tracks.iter().find(|t| t.name == "b").unwrap();
        assert_eq!(b.x.parent, Some(folder), "in the folder");
        assert_eq!(b.output, Some(folder));
        // On the folder itself: all on new tracks inside it.
        let (op, say) = plan(&q, &tm, &files, Some(folder), 0.0, ImportMode::Tracks).unwrap();
        assert_eq!(say, "3 files on 3 new tracks");
        apply(&mut q, &op).unwrap();
        assert_eq!(
            q.tracks
                .iter()
                .filter(|t| t.x.parent == Some(folder))
                .count(),
            2 + 1 + 3
        );
    }
}

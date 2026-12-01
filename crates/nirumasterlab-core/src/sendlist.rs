//! "Send to MASTERLAB" from REAPER: reaper-suite's action renders the
//! project's regions as premasters and writes a send list; `nirumasterlab
//! --send LIST` makes or updates the project from it and opens it.
//!
//! The list is UTF-8 text, one entry per line, fields separated by tabs,
//! `#` comments; the first line is the header:
//!
//! ```text
//! nirumasterlab-send 1
//! project <TAB> /abs/path/Album.nmlab
//! album   <TAB> Album
//! artist  <TAB> Artist            (optional)
//! rate    <TAB> 48000             (optional)
//! track   <TAB> Title <TAB> /abs/path/premaster.wav   (in order)
//! note    <TAB> free text          (optional, shown to the user)
//! ```
//!
//! Updating an existing project keeps every setting: a track whose title
//! matches (case and spacing aside) gets the new mix in its first clip
//! (as "Replace mix" does), new titles are added at the end, tracks the
//! list does not name are kept.
use crate::project::{Project, Track};
use std::path::PathBuf;

/// A parsed send list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SendList {
    pub project: PathBuf,
    pub album: String,
    pub artist: String,
    pub rate: u32,
    pub tracks: Vec<(String, PathBuf)>,
    pub notes: Vec<String>,
}

pub const HEADER: &str = "nirumasterlab-send";

/// Read a send list.
pub fn parse(text: &str) -> Result<SendList, String> {
    let mut lines = text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'));
    let head = lines.next().unwrap_or_default();
    let mut h = head.split_whitespace();
    if h.next() != Some(HEADER) {
        return Err("not a NIRUMASTERLAB send list".into());
    }
    let ver: u32 = h.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    if ver != 1 {
        return Err(format!("send list version {ver} is not known here"));
    }
    let mut s = SendList::default();
    for l in lines {
        let f: Vec<&str> = l.split('\t').collect();
        match (f[0].trim(), f.len()) {
            ("project", n) if n >= 2 => s.project = PathBuf::from(f[1].trim()),
            ("album", n) if n >= 2 => s.album = f[1].trim().to_string(),
            ("artist", n) if n >= 2 => s.artist = f[1].trim().to_string(),
            ("rate", n) if n >= 2 => s.rate = f[1].trim().parse().unwrap_or(0),
            ("track", n) if n >= 3 => s
                .tracks
                .push((f[1].trim().to_string(), PathBuf::from(f[2].trim()))),
            ("note", n) if n >= 2 => s.notes.push(f[1..].join(" ").trim().to_string()),
            _ => {}
        }
    }
    if s.project.as_os_str().is_empty() {
        return Err("the send list names no project".into());
    }
    if s.tracks.is_empty() {
        return Err("the send list has no tracks".into());
    }
    Ok(s)
}

fn same(a: &str, b: &str) -> bool {
    let n = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    n(a) == n(b)
}

/// The project after the list: `existing` updated, or a new one (with
/// `new_folder` as its deliverables folder). Returns the project and a
/// line saying what happened.
pub fn apply(s: &SendList, existing: Option<Project>, new_folder: &str) -> (Project, String) {
    let fresh = existing.is_none();
    let mut p = existing.unwrap_or_else(|| {
        let mut p = Project::default();
        p.deliver.folder = new_folder.to_string();
        p
    });
    if p.album.title.trim().is_empty() {
        p.album.title = s.album.clone();
    }
    if p.album.artist.trim().is_empty() {
        p.album.artist = s.artist.clone();
    }
    let (mut replaced, mut added) = (0, 0);
    for (title, file) in &s.tracks {
        let f = file.to_string_lossy().to_string();
        match p.tracks.iter_mut().find(|t| same(&t.name(), title)) {
            Some(t) => {
                if t.file != f {
                    t.file = f;
                    replaced += 1;
                }
            }
            None => {
                let gap = if p.tracks.is_empty() { 0.0 } else { 2.0 };
                p.tracks.push(Track {
                    file: f,
                    title: title.clone(),
                    gap,
                    ..Default::default()
                });
                added += 1;
            }
        }
    }
    let what = if fresh {
        format!("New project with {added} tracks from REAPER")
    } else {
        format!("From REAPER: {replaced} new mixes, {added} new tracks")
    };
    (p, what)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "nirumasterlab-send 1\n# rendered by REAPER\nproject\t/m/Grav/Grav.nmlab\nalbum\tGrav\nartist\tNiru\nrate\t48000\ntrack\tIntro\t/m/Grav/Premasters/Intro.wav\ntrack\tAsh  Field\t/m/Grav/Premasters/Ash Field.wav\nnote\tMaster FX bypassed for the render: ReaLimit\n";

    #[test]
    fn a_send_list_reads() {
        let s = parse(LIST).unwrap();
        assert_eq!(s.project, PathBuf::from("/m/Grav/Grav.nmlab"));
        assert_eq!(s.album, "Grav");
        assert_eq!(s.artist, "Niru");
        assert_eq!(s.rate, 48000);
        assert_eq!(s.tracks.len(), 2);
        assert_eq!(
            s.tracks[1].1,
            PathBuf::from("/m/Grav/Premasters/Ash Field.wav")
        );
        assert_eq!(s.notes, vec!["Master FX bypassed for the render: ReaLimit"]);
        assert!(parse("hello").is_err());
        assert!(parse("nirumasterlab-send 2\nproject\t/x\ntrack\ta\t/b").is_err());
        assert!(parse("nirumasterlab-send 1\nproject\t/x\n").is_err());
        assert!(parse("nirumasterlab-send 1\r\nproject\t/x\r\ntrack\ta\t/b.wav\r\n").is_ok());
    }

    #[test]
    fn a_new_project_and_an_update_that_keeps_settings() {
        let s = parse(LIST).unwrap();
        let (p, what) = apply(&s, None, "~/Music/Masters");
        assert!(what.contains("2 tracks"));
        assert_eq!(p.album.title, "Grav");
        assert_eq!(p.deliver.folder, "~/Music/Masters");
        assert_eq!(p.tracks[0].gap, 0.0);
        assert_eq!(p.tracks[1].gap, 2.0);
        // Settings made in NIRUMASTERLAB, then a new render of one song
        // and a new song.
        let mut q = p.clone();
        q.tracks[1].offset = -1.5;
        q.tracks[1].fade_out = 4.0;
        q.album.title = "Grav (deluxe)".into();
        let s2 = parse(
            "nirumasterlab-send 1\nproject\t/m/Grav/Grav.nmlab\nalbum\tGrav\ntrack\tash field\t/m/Grav/Premasters/Ash Field v2.wav\ntrack\tOutro\t/m/Grav/Premasters/Outro.wav\n",
        )
        .unwrap();
        let (r, what) = apply(&s2, Some(q), "x");
        assert_eq!(what, "From REAPER: 1 new mixes, 1 new tracks");
        assert_eq!(r.tracks.len(), 3);
        assert_eq!(r.tracks[1].file, "/m/Grav/Premasters/Ash Field v2.wav");
        assert_eq!(r.tracks[1].offset, -1.5);
        assert_eq!(r.tracks[1].fade_out, 4.0);
        assert_eq!(r.tracks[2].title, "Outro");
        assert_eq!(r.album.title, "Grav (deluxe)");
    }
}

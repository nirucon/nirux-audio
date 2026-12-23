//! The words of the DISK AND MEDIA panel (1.5.0; the panel itself is
//! `Panels::draw_disk`): what takes the project folder's space and what
//! each tool would do, from a `mediatools::DiskReport`.
use crate::mediatools::DiskReport;
use crate::taketools::{bytes, size_text};

/// The media files nothing in the project uses that may go (nothing
/// keeps them, or only undo steps or autosaves do); files that versions
/// you saved keep are left out.
pub fn unused_files(r: &DiskReport) -> Vec<String> {
    let u = &r.unused;
    u.free
        .iter()
        .chain(&u.undo)
        .chain(&u.versions)
        .map(|f| f.0.clone())
        .collect()
}

fn files(n: usize) -> String {
    format!("{n} {}", if n == 1 { "file" } else { "files" })
}

/// The top line: the folder, its audio, an archive's note.
pub fn head(r: &DiskReport) -> String {
    let mut s = format!(
        "{} in the project folder, {} of it audio",
        size_text(r.total),
        size_text(r.media)
    );
    if r.archive {
        s.push_str(" (an archive: it unpacks when opened)");
    }
    s
}

/// One line per track, the biggest first: (name, what plays, the other
/// takes).
pub fn track_rows(r: &DiskReport) -> Vec<(String, String, String)> {
    let mut v: Vec<_> = r.tracks.iter().filter(|t| t.files > 0).collect();
    v.sort_by_key(|t| std::cmp::Reverse(t.playing + t.idle));
    v.into_iter()
        .map(|t| {
            (
                t.name.clone(),
                format!("PLAYS {}", size_text(t.playing)),
                if t.idle_takes == 0 {
                    "no other takes".to_string()
                } else {
                    format!(
                        "{} OTHER {} {}",
                        size_text(t.idle),
                        if t.idle_takes == 1 { "TAKE" } else { "TAKES" },
                        t.idle_takes
                    )
                },
            )
        })
        .collect()
}

/// Takes that do not play, in all tracks.
pub fn idle_takes(r: &DiskReport) -> u32 {
    r.tracks.iter().map(|t| t.idle_takes).sum()
}

/// The unused media lines: (text, can go).
pub fn unused_rows(r: &DiskReport) -> Vec<(String, bool)> {
    let u = &r.unused;
    let mut v = Vec::new();
    let line = |what: &str, l: &[(String, u64)]| {
        format!("{what}: {} ({})", files(l.len()), size_text(bytes(l)))
    };
    if !u.free.is_empty() {
        v.push((line("Nothing uses them", &u.free), true));
    }
    if !u.undo.is_empty() {
        v.push((line("Only undo steps keep them", &u.undo), true));
    }
    if !u.versions.is_empty() {
        v.push((line("Only autosave versions keep them", &u.versions), true));
    }
    if !u.saved.is_empty() {
        v.push((
            line("Versions you saved (Ctrl+S) keep them, they stay", &u.saved),
            false,
        ));
    }
    if v.is_empty() {
        v.push(("Every audio file is used by the project.".into(), false));
    }
    v
}

/// The versions line.
pub fn versions_row(r: &DiskReport) -> String {
    format!(
        "{} saved ({}), {} autosave ({}); restore or compare them with Ctrl+Alt+O",
        r.saved_versions.0,
        size_text(r.saved_versions.1),
        r.auto_versions.0,
        size_text(r.auto_versions.1)
    )
}

/// The outside files' line (COLLECT).
pub fn outside_row(r: &DiskReport) -> String {
    let here: Vec<_> = r.outside.iter().filter(|o| !o.missing).collect();
    let gone = r.outside.len() - here.len();
    if r.outside.is_empty() {
        return "No plugin uses a file from outside the project folder.".into();
    }
    let mut s = format!(
        "{} outside the folder ({}) that plugins use",
        files(here.len()),
        size_text(r.outside_bytes())
    );
    if gone > 0 {
        s.push_str(&format!(", {gone} moved ones with a copy here"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mediatools::{Outside, TrackDisk};
    use crate::taketools::MediaReport;

    #[test]
    fn the_panel_says_what_takes_space_and_what_may_go() {
        let r = DiskReport {
            total: 3_000_000_000,
            media: 2_500_000_000,
            tracks: vec![
                TrackDisk {
                    name: "VOC".into(),
                    playing: 100_000_000,
                    idle: 400_000_000,
                    takes: 5,
                    idle_takes: 4,
                    files: 5,
                    ..Default::default()
                },
                TrackDisk {
                    name: "GTR".into(),
                    playing: 900_000_000,
                    takes: 1,
                    files: 1,
                    ..Default::default()
                },
                TrackDisk {
                    name: "SYNTH".into(),
                    ..Default::default()
                },
            ],
            unused: MediaReport {
                free: vec![("media/a.wav".into(), 1_000_000)],
                saved: vec![("media/g.wav".into(), 2_000_000)],
                saved_files: 1,
                ..Default::default()
            },
            outside: vec![Outside {
                path: "/x/kick.wav".into(),
                bytes: 5000,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(
            head(&r),
            "3.00 GB in the project folder, 2.50 GB of it audio"
        );
        let t = track_rows(&r);
        assert_eq!(t.len(), 2, "tracks without audio are left out");
        assert_eq!(t[0].0, "GTR", "the biggest first");
        assert_eq!(t[1].2, "400.0 MB OTHER TAKES 4");
        assert_eq!(idle_takes(&r), 4);
        let u = unused_rows(&r);
        assert_eq!(u[0], ("Nothing uses them: 1 file (1.0 MB)".into(), true));
        assert!(!u[1].1 && u[1].0.contains("they stay"));
        assert_eq!(
            unused_files(&r),
            vec!["media/a.wav"],
            "never what a saved version keeps"
        );
        assert_eq!(
            outside_row(&r),
            "1 file outside the folder (5 KB) that plugins use"
        );
    }
}

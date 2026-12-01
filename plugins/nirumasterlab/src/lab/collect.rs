//! Collect and save: copy every file a project uses (mixes, references,
//! covers) into one folder with the project file, so the folder can be
//! backed up or moved to another computer as it is. Paths in the saved
//! project are relative ("Audio/01 Ash Field.wav").
use nirumasterlab_core::project::Project;
use nirumasterlab_core::render::Progress;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Copy into `dir` (`dir/Audio`, `dir/References`, `dir/Covers`) and
/// save the project there; returns the saved project and the number of
/// files copied. A file already in place is not copied again; two
/// different files with the same name get a number.
pub fn collect(p: &Project, dir: &Path, prog: &Progress) -> Result<(Project, usize), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut q = p.clone();
    let mut copied = 0usize;
    // Source path -> new path (a file used by several clips is copied once).
    let mut done: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut taken: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut place = |src: &str, sub: &str, copied: &mut usize| -> Result<String, String> {
        if src.is_empty() {
            return Ok(String::new());
        }
        let abs = p.resolve(src);
        let abs = std::fs::canonicalize(&abs).unwrap_or(abs);
        if let Some(n) = done.get(&abs) {
            return Ok(n.to_string_lossy().to_string());
        }
        let name = abs
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        let folder = dir.join(sub);
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let mut target = folder.join(&name);
        let mut k = 2;
        while let Some(other) = taken.get(&target) {
            if other == &abs {
                break;
            }
            let stem = Path::new(&name)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let ext = Path::new(&name)
                .extension()
                .map(|s| format!(".{}", s.to_string_lossy()))
                .unwrap_or_default();
            target = folder.join(format!("{stem} ({k}){ext}"));
            k += 1;
        }
        let same = std::fs::canonicalize(&target).ok() == Some(abs.clone());
        if !same {
            if !abs.exists() {
                return Err(format!("missing: {}", abs.display()));
            }
            // Copy to a temporary name, then rename: never a half file.
            let tmp = target.with_extension("part");
            std::fs::copy(&abs, &tmp).map_err(|e| format!("{}: {e}", abs.display()))?;
            std::fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
            *copied += 1;
        }
        taken.insert(target.clone(), abs.clone());
        done.insert(abs, target.clone());
        Ok(target.to_string_lossy().to_string())
    };
    let n = q.tracks.len().max(1);
    for (i, t) in q.tracks.iter_mut().enumerate() {
        prog.set(i as f32 / n as f32, &format!("Collecting track {}", i + 1));
        let mut all = t.all_clips();
        for c in all.iter_mut() {
            c.file = place(&c.file, "Audio", &mut copied)?;
        }
        t.set_all_clips(all);
        t.cover = place(&t.cover, "Covers", &mut copied)?;
    }
    for r in q.references.iter_mut() {
        *r = place(r, "References", &mut copied)?;
    }
    q.album.cover = place(&q.album.cover, "Covers", &mut copied)?;
    let name = p
        .path
        .as_ref()
        .and_then(|x| x.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| {
            let t = if p.album.title.trim().is_empty() {
                "Album".to_string()
            } else {
                p.album.title.clone()
            };
            format!("{}.nmlab", nirumasterlab_core::render::file_name(&t))
        });
    // The deliverables go next to the project too.
    q.deliver.folder = dir.join("Deliverables").to_string_lossy().to_string();
    let path = dir.join(name);
    q.save(&path)?;
    prog.set(1.0, "Collected");
    Ok((q, copied))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nirumasterlab_core::project::{Clip, Track};

    #[test]
    fn collects_every_source_once_with_relative_paths() {
        let root = std::env::temp_dir().join(format!("nmlab-collect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = root.join("elsewhere");
        std::fs::create_dir_all(src.join("a")).unwrap();
        std::fs::create_dir_all(src.join("b")).unwrap();
        std::fs::write(src.join("a/mix.wav"), b"one").unwrap();
        std::fs::write(src.join("b/mix.wav"), b"two").unwrap();
        std::fs::write(src.join("ref.flac"), b"ref").unwrap();
        std::fs::write(src.join("cover.jpg"), b"jpg").unwrap();
        let mut p = Project::default();
        p.album.title = "Åska".into();
        p.album.cover = src.join("cover.jpg").to_string_lossy().to_string();
        p.references
            .push(src.join("ref.flac").to_string_lossy().to_string());
        let mut t = Track {
            file: src.join("a/mix.wav").to_string_lossy().to_string(),
            ..Default::default()
        };
        // A split: the same file twice, copied once.
        t.clips.push(Clip {
            file: src.join("a/mix.wav").to_string_lossy().to_string(),
            start: 1.0,
            ..Default::default()
        });
        p.tracks.push(t);
        p.tracks.push(Track {
            file: src.join("b/mix.wav").to_string_lossy().to_string(),
            ..Default::default()
        });
        let dir = root.join("Collected");
        let (q, n) = collect(&p, &dir, &Progress::default()).unwrap();
        assert_eq!(n, 4);
        let text = std::fs::read_to_string(dir.join("Åska.nmlab")).unwrap();
        assert!(text.contains("file = \"Audio/mix.wav\""), "{text}");
        assert!(text.contains("file = \"Audio/mix (2).wav\""), "{text}");
        assert!(text.contains("References/ref.flac"));
        assert_eq!(
            std::fs::read(dir.join("Audio/mix (2).wav")).unwrap(),
            b"two"
        );
        assert_eq!(q.track_path(0), dir.join("Audio/mix.wav"));
        // Collecting again copies nothing.
        let (_, n2) = collect(&q, &dir, &Progress::default()).unwrap();
        assert_eq!(n2, 0);
        // Moved elsewhere, it still opens with its files.
        let moved = root.join("Moved");
        std::fs::rename(&dir, &moved).unwrap();
        let r = Project::load(&moved.join("Åska.nmlab")).unwrap();
        assert!(r.track_path(1).exists());
        assert!(r.resolve(&r.tracks[0].clips[0].file).exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}

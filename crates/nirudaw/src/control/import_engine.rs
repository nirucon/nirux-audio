//! 1.11.0 proj in the engine: several audio files dropped at once are
//! decoded on a worker thread (whole files, up to `LONG_FRAMES`), with
//! progress, so neither the engine nor the UI waits; then they go in as
//! one undo step (`dropimport::plan`).
use super::*;
use crate::dropimport::{ImportMode, Imported};

/// A drop being decoded, and where it goes.
pub(super) struct Importing {
    pub(super) dir: PathBuf,
    pub(super) track: Option<u32>,
    pub(super) beat: f64,
    pub(super) mode: ImportMode,
    pub(super) rx: mpsc::Receiver<Vec<Result<Imported, String>>>,
}

/// Decode `paths` (in their order) into `dir`'s media folder at `rate`,
/// telling the progress through `progress` (files done, of how many).
pub(super) fn decode_all(
    dir: &Path,
    paths: &[PathBuf],
    rate: u32,
    progress: &mut dyn FnMut(usize, usize),
) -> Vec<Result<Imported, String>> {
    let n = paths.len();
    let mut out = Vec::with_capacity(n);
    for (k, path) in paths.iter().enumerate() {
        progress(k, n);
        let one = crate::engine::media::import(dir, path, rate).and_then(|rel| {
            let m = Media::open(&dir.join(&rel))?;
            Ok(Imported {
                stem: path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                file: rel,
                frames: m.frames,
                channels: m.channels,
            })
        });
        out.push(one.map_err(|e| format!("{}: {e}", path.display())));
    }
    progress(n, n);
    out
}

impl Engine {
    /// ImportFiles: the files decode on a worker thread.
    pub(super) fn import_files(
        &mut self,
        paths: Vec<PathBuf>,
        track: Option<u32>,
        beat: f64,
        mode: ImportMode,
    ) {
        let paths = crate::dropimport::sorted(paths);
        if paths.is_empty() {
            return;
        }
        let (dir, rate) = (self.dir.clone(), self.audio.rate());
        let (tx, rx) = mpsc::channel();
        let (ptx, prx) = mpsc::channel();
        let job = paths.clone();
        let d2 = dir.clone();
        std::thread::Builder::new()
            .name("nirudaw-import".into())
            .spawn(move || {
                let mut progress = |k: usize, n: usize| {
                    let _ = ptx.send(FromEngine::Progress {
                        what: if k < n {
                            format!("Import {} of {n}", k + 1)
                        } else {
                            "Import".into()
                        },
                        done: if k < n {
                            (k as f32 / n as f32).min(0.999)
                        } else {
                            1.0
                        },
                    });
                };
                let r = decode_all(&d2, &job, rate, &mut progress);
                let _ = tx.send(r);
            })
            .ok();
        self.workers.push(prx);
        self.imports.push(Importing {
            dir,
            track,
            beat,
            mode,
            rx,
        });
        self.message(
            &format!(
                "Importing {} {} ...",
                paths.len(),
                if paths.len() == 1 { "file" } else { "files" }
            ),
            false,
        );
    }

    /// Drops that are decoded go in (one undo step each).
    pub(super) fn imports_tick(&mut self) {
        let mut done = Vec::new();
        self.imports.retain(|j| match j.rx.try_recv() {
            Ok(r) => {
                done.push((j.dir.clone(), j.track, j.beat, j.mode, r));
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        for (dir, track, beat, mode, r) in done {
            if dir != self.dir {
                self.message(
                    "Import: another project is open now; the files were left out",
                    true,
                );
                continue;
            }
            let mut files = Vec::new();
            let mut errors = Vec::new();
            for x in r {
                match x {
                    Ok(f) => files.push(f),
                    Err(e) => errors.push(e),
                }
            }
            for f in &files {
                if let Some(l) = &self.mirror.leader {
                    l.media(&f.file);
                }
                self.broadcast(&FromEngine::Media {
                    file: f.file.clone(),
                });
            }
            let tm = self.tempo();
            match crate::dropimport::plan(&self.project, &tm, &files, track, beat, mode) {
                Some((op, say)) => {
                    if self.apply(op, None) {
                        if errors.is_empty() {
                            self.message(&say, false);
                        } else {
                            self.message(
                                &format!("{say}; not imported: {}", errors.join("; ")),
                                true,
                            );
                        }
                    }
                }
                None if !errors.is_empty() => {
                    self.message(&format!("Import: {}", errors.join("; ")), true)
                }
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_decode_in_order_with_progress_and_errors_say_which() {
        let d = std::env::temp_dir().join(format!("nirudaw-imp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        let mono: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let a = d.join("src/a.wav");
        crate::engine::media::write_wav_f32(&a, 48_000, &[&mono]).unwrap();
        let b = d.join("src/b.wav");
        crate::engine::media::write_wav_f32(&b, 44_100, &[&mono, &mono]).unwrap();
        let bad = d.join("src/not audio.wav");
        std::fs::write(&bad, b"nothing").unwrap();
        let mut seen = Vec::new();
        let r = decode_all(&d, &[a, b, bad], 48_000, &mut |k, n| seen.push((k, n)));
        assert_eq!(seen, [(0, 3), (1, 3), (2, 3), (3, 3)]);
        let a = r[0].as_ref().unwrap();
        assert_eq!((a.stem.as_str(), a.frames, a.channels), ("a", 4800, 1));
        let b = r[1].as_ref().unwrap();
        assert_eq!(b.channels, 2);
        assert!(b.frames > 4800, "resampled to the project rate");
        assert!(d.join(&b.file).exists());
        assert!(r[2].as_ref().unwrap_err().contains("not audio.wav"));
        let _ = std::fs::remove_dir_all(d);
    }
}

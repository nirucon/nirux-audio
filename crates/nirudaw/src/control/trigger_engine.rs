//! 1.13.0 trigger in the engine: TRIGGER's audio results (NEW AUDIO
//! TRACK, ONE TRACK PER SLOT, REPLACE IN PLACE) render on a worker thread
//! (`trigger::make`, as `nirudaw trigger --apply` does) and come in as one
//! undo step once the files are written.
use super::*;

/// A trigger render done: its ops, what to say and the new files.
pub(super) struct TriggerDone {
    result: Result<(Op, String, Vec<String>), String>,
}

impl Engine {
    pub(super) fn trigger(&mut self, job: crate::trigger::Job) {
        let what = "Trigger".to_string();
        let dir = self.dir.clone();
        let project = self.project.clone();
        let (tx, rx) = mpsc::channel();
        let (ptx, prx) = mpsc::channel();
        let w2 = what.clone();
        std::thread::Builder::new()
            .name("nirudaw-trigger".into())
            .spawn(move || {
                let mut last = Instant::now();
                let mut progress = |f: f32| {
                    if last.elapsed() > Duration::from_millis(100) {
                        last = Instant::now();
                        let _ = ptx.send(FromEngine::Progress {
                            what: w2.clone(),
                            done: f.min(0.999),
                        });
                    }
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    crate::trigger::make(&dir, &project, &job, &mut progress)
                }))
                .unwrap_or_else(|_| Err("the render failed".into()));
                let _ = ptx.send(FromEngine::Progress {
                    what: w2,
                    done: 1.0,
                });
                let _ = tx.send(TriggerDone { result });
            })
            .ok();
        self.workers.push(prx);
        self.trigger_rx.push(rx);
        self.message(&format!("{what} ..."), false);
    }

    pub(super) fn trigger_tick(&mut self) {
        let mut done = Vec::new();
        self.trigger_rx.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        for r in done {
            let (op, say, files) = match r.result {
                Ok(x) => x,
                Err(e) => {
                    self.message(&e, true);
                    continue;
                }
            };
            for file in &files {
                if let Some(l) = &self.mirror.leader {
                    l.media(file);
                }
                self.broadcast(&FromEngine::Media { file: file.clone() });
            }
            if self.apply(op, None) {
                self.message(&format!("{say} (Ctrl+Z undoes)"), false);
            }
        }
    }
}

//! 1.17 load: LOADING, what a project's open is doing until it can
//! really play. The engine makes the plugins and gives them their state
//! (n of N), opens the audio files, and then waits for the plugins that
//! load in the background (NIRUDRUMS' samples, NIRUSAMPLE's file, models)
//! to say they are done (`Shared::set_loading` / `end_loading`). The
//! window shows it as a thin bar in the middle; play waits until READY.
//! Progress goes out about 20 times a second at most, and nothing of it
//! runs on the audio thread.
use crate::engine::host::LoadStep;
use crate::ipc::{FromEngine, TransportCmd};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Progress messages at most this often.
pub const EVERY: Duration = Duration::from_millis(50);
/// A plugin still loading after this is left to finish on its own (and
/// named at the end): the project plays meanwhile.
pub const GIVE_UP: Duration = Duration::from_secs(180);

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    /// The project's name.
    pub project: String,
    /// PLUGINS, AUDIO FILES, SAMPLES or READY.
    pub phase: String,
    /// What is loading now ("NIRUDRUMS (DRUMS): MORBID: Loading 812/5913
    /// samples").
    pub what: String,
    pub done: u32,
    pub total: u32,
    /// 0..1 where known, below 0 where not (a calm moving bar).
    pub frac: f32,
    pub ready: bool,
    /// What failed (shown in a short list at the end).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<String>,
}

/// A project's load being watched (the engine keeps one while it runs).
pub struct Watch {
    project: String,
    started: Instant,
    sent: Option<Instant>,
    /// The background loads seen, by name (their count is the total).
    seen: Vec<String>,
    /// A play, record or toggle asked for while loading.
    pub after: Option<TransportCmd>,
}

impl Watch {
    pub fn new(project: &str) -> Watch {
        Watch {
            project: project.to_string(),
            started: Instant::now(),
            sent: None,
            seen: Vec::new(),
            after: None,
        }
    }

    fn due(&mut self, force: bool) -> bool {
        let now = Instant::now();
        if force || self.sent.is_none_or(|t| now.duration_since(t) >= EVERY) {
            self.sent = Some(now);
            true
        } else {
            false
        }
    }

    fn msg(&self, phase: &str, what: String, done: usize, total: usize, frac: f32) -> FromEngine {
        FromEngine::Loading {
            p: Progress {
                project: self.project.clone(),
                phase: phase.into(),
                what,
                done: done as u32,
                total: total as u32,
                frac,
                ready: false,
                failed: Vec::new(),
            },
        }
    }

    /// A step of making the plugins and opening the audio files: a
    /// message when one is due.
    pub fn step(&mut self, s: LoadStep) -> Option<FromEngine> {
        match s {
            LoadStep::Plugin { done, total, name } => {
                let first = done == 0;
                self.due(first).then(|| {
                    self.msg(
                        "PLUGINS",
                        format!("Starting {name}"),
                        done,
                        total,
                        done as f32 / total.max(1) as f32,
                    )
                })
            }
            LoadStep::Audio { done, total } => self.due(false).then(|| {
                self.msg(
                    "AUDIO FILES",
                    "Opening audio files".to_string(),
                    done,
                    total,
                    if total > 0 {
                        done as f32 / total as f32
                    } else {
                        -1.0
                    },
                )
            }),
        }
    }

    /// The plugins' own loads: `slots` are (the plugin's name and track,
    /// its `Shared::loading()`). A progress message when due, and true
    /// when the project is ready (the message is then READY).
    pub fn poll(
        &mut self,
        slots: &[(String, niruaudio::shared::LoadState)],
    ) -> (Option<FromEngine>, bool) {
        let busy: Vec<(&String, &(String, f32))> = slots
            .iter()
            .filter_map(|(n, (l, _))| l.as_ref().map(|l| (n, l)))
            .collect();
        for (n, _) in &busy {
            if !self.seen.contains(n) {
                self.seen.push((*n).clone());
            }
        }
        let late = self.started.elapsed() >= GIVE_UP;
        if busy.is_empty() || late {
            let mut failed: Vec<String> = slots
                .iter()
                .filter_map(|(n, (_, e))| e.as_ref().map(|e| format!("{n}: {e}")))
                .collect();
            if late {
                failed.extend(busy.iter().map(|(n, _)| format!("{n}: still loading")));
            }
            let total = self.seen.len();
            return (
                Some(FromEngine::Loading {
                    p: Progress {
                        project: self.project.clone(),
                        phase: "READY".into(),
                        what: String::new(),
                        done: total as u32,
                        total: total as u32,
                        frac: 1.0,
                        ready: true,
                        failed,
                    },
                }),
                true,
            );
        }
        if !self.due(false) {
            return (None, false);
        }
        let total = self.seen.len().max(1);
        let done = total.saturating_sub(busy.len());
        // Known fractions count; a load that does not say counts as half.
        let part: f32 = busy
            .iter()
            .map(|(_, (_, f))| if *f >= 0.0 { f.min(1.0) } else { 0.5 })
            .sum();
        let known = busy.iter().any(|(_, (_, f))| *f >= 0.0);
        let frac = if known {
            (done as f32 + part) / total as f32
        } else {
            -1.0
        };
        let (name, (what, _)) = busy[0];
        let what = if what.is_empty() {
            name.clone()
        } else {
            format!("{name}: {what}")
        };
        (Some(self.msg("SAMPLES", what, done, total, frac)), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(m: Option<FromEngine>) -> Option<Progress> {
        match m {
            Some(FromEngine::Loading { p }) => Some(p),
            _ => None,
        }
    }

    #[test]
    fn plugins_then_samples_then_ready_with_what_failed() {
        let mut w = Watch::new("SONG");
        let p = progress(w.step(LoadStep::Plugin {
            done: 0,
            total: 12,
            name: "NIRUDRUMS",
        }))
        .expect("the first plugin is always told");
        assert_eq!((p.phase.as_str(), p.done, p.total), ("PLUGINS", 0, 12));
        assert_eq!(p.what, "Starting NIRUDRUMS");
        // Within 50 ms nothing more goes out (about 20 a second).
        assert!(w
            .step(LoadStep::Plugin {
                done: 1,
                total: 12,
                name: "NIRUEQ"
            })
            .is_none());
        std::thread::sleep(EVERY);
        let drums = ("NIRUDRUMS (DRUMS)".to_string(),);
        let slots = vec![
            (
                drums.0.clone(),
                (Some(("MORBID: Loading 812/5913 samples".into(), 0.4)), None),
            ),
            (
                "NIRUSAMPLE (KICK)".into(),
                (Some((String::new(), -1.0)), None),
            ),
            ("NIRUEQ (GTR)".into(), (None, None)),
        ];
        let (m, done) = w.poll(&slots);
        assert!(!done);
        let p = progress(m).unwrap();
        assert_eq!(p.phase, "SAMPLES");
        assert_eq!(
            p.what,
            "NIRUDRUMS (DRUMS): MORBID: Loading 812/5913 samples"
        );
        assert_eq!((p.done, p.total), (0, 2));
        assert!((p.frac - 0.45).abs() < 1e-3, "{}", p.frac);
        // The sample fails, the kit finishes: READY, the failure listed.
        let slots = vec![
            (drums.0.clone(), (None, None)),
            (
                "NIRUSAMPLE (KICK)".into(),
                (None, Some("kick.wav: not found".into())),
            ),
        ];
        let (m, done) = w.poll(&slots);
        assert!(done);
        let p = progress(m).unwrap();
        assert!(p.ready && p.phase == "READY");
        assert_eq!(p.failed, ["NIRUSAMPLE (KICK): kick.wav: not found"]);
    }

    #[test]
    fn a_project_without_background_loads_is_ready_at_once() {
        let mut w = Watch::new("EMPTY");
        let (m, done) = w.poll(&[("NIRUEQ (GTR)".into(), (None, None))]);
        assert!(done);
        assert!(progress(m).unwrap().failed.is_empty());
    }
}

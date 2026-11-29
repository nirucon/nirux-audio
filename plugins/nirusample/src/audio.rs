//! The audio the studio works on (recordings, edits, printed effects):
//! planar channels at one rate, and the progress and cancel flags of a
//! long job on the worker thread.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// One or two channels of equal length at `rate` Hz.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub rate: f32,
    pub ch: Vec<Vec<f32>>,
}

impl Audio {
    /// Audio from channels (cut to the shortest; at most two kept).
    pub fn new(rate: f32, mut ch: Vec<Vec<f32>>) -> Audio {
        ch.truncate(2);
        if ch.is_empty() {
            ch.push(Vec::new());
        }
        let n = ch.iter().map(Vec::len).min().unwrap_or(0);
        for c in ch.iter_mut() {
            c.truncate(n);
        }
        Audio { rate, ch }
    }

    /// Silence of `frames` frames.
    pub fn silence(rate: f32, channels: usize, frames: usize) -> Audio {
        Audio {
            rate,
            ch: vec![vec![0.0; frames]; channels.clamp(1, 2)],
        }
    }

    /// Frames.
    pub fn len(&self) -> usize {
        self.ch.first().map_or(0, Vec::len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn channels(&self) -> usize {
        self.ch.len()
    }

    pub fn stereo(&self) -> bool {
        self.ch.len() > 1
    }

    pub fn seconds(&self) -> f32 {
        self.len() as f32 / self.rate.max(1.0)
    }

    /// Frames `a..b` (clamped) as new audio.
    pub fn slice(&self, a: usize, b: usize) -> Audio {
        let n = self.len();
        let (a, b) = (a.min(n), b.min(n).max(a.min(n)));
        Audio {
            rate: self.rate,
            ch: self.ch.iter().map(|c| c[a..b].to_vec()).collect(),
        }
    }

    /// The mono mix (the mean of the channels).
    pub fn mono(&self) -> Vec<f32> {
        match self.ch.len() {
            0 => Vec::new(),
            1 => self.ch[0].clone(),
            _ => self.ch[0]
                .iter()
                .zip(&self.ch[1])
                .map(|(a, b)| 0.5 * (a + b))
                .collect(),
        }
    }

    /// The largest absolute sample.
    pub fn peak(&self) -> f32 {
        self.ch
            .iter()
            .flat_map(|c| c.iter())
            .fold(0.0f32, |m, v| m.max(v.abs()))
    }

    /// The same audio with two channels (mono is copied to both).
    pub fn to_stereo(&self) -> Audio {
        if self.stereo() {
            return self.clone();
        }
        Audio {
            rate: self.rate,
            ch: vec![self.ch[0].clone(), self.ch[0].clone()],
        }
    }

    /// Memory in bytes (for the undo budget).
    pub fn bytes(&self) -> usize {
        self.len() * self.channels() * 4
    }
}

/// Progress (0..1) and cancel flag of a job, shared with the editor.
#[derive(Default)]
pub struct Job {
    progress: AtomicU32,
    cancel: AtomicBool,
}

impl Job {
    pub fn new() -> Job {
        Job::default()
    }

    /// Report progress, 0..1.
    pub fn set(&self, f: f32) {
        self.progress
            .store((f.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);
    }

    pub fn progress(&self) -> f32 {
        self.progress.load(Ordering::Relaxed) as f32 / 1000.0
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// True when the user cancelled: a job returns as soon as it sees it
    /// (what it returns is thrown away).
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn reset(&self) {
        self.cancel.store(false, Ordering::Relaxed);
        self.set(0.0);
    }
}

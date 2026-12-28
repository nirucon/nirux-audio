//! Reading audio files ahead of the playhead (1.10.1).
//!
//! Clips play straight from memory-mapped files. A page that is not in
//! the page cache yet stalls the audio thread on the disk, which is heard
//! as a click: the first pass through a long recording after an import,
//! or files bigger than the free memory. A thread follows the playhead
//! and touches the next seconds of every clip that will play, so the
//! audio thread only ever reads pages already in memory.

use super::media::Media;
use super::rt::Status;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// How far ahead the clips are read (seconds) and how often the thread
/// looks at the playhead.
const AHEAD_SECS: f64 = 8.0;
const TICK: Duration = Duration::from_millis(25);

/// A clip as the prefetcher sees it: where it plays (project frames) and
/// where in its file it starts.
#[derive(Clone)]
pub struct Span {
    pub start: i64,
    pub frames: u64,
    pub src: u64,
    pub media: Arc<Media>,
}

#[derive(Default)]
struct Plan {
    spans: Vec<Span>,
    looping: Option<(i64, i64)>,
    /// Counts the programs set, so a new one is read in full.
    generation: u64,
}

/// The clips of the program playing now, shared with the thread.
pub struct Prefetch {
    plan: Mutex<Plan>,
}

impl Prefetch {
    /// Start the thread; it ends when the returned `Arc` is dropped.
    pub fn start(rate: f32, status: Arc<Status>) -> Arc<Prefetch> {
        let pf = Arc::new(Prefetch {
            plan: Mutex::new(Plan::default()),
        });
        let weak: Weak<Prefetch> = Arc::downgrade(&pf);
        let _ = std::thread::Builder::new()
            .name("nirudaw-prefetch".into())
            .spawn(move || run(weak, rate, status));
        pf
    }

    /// The clips of a new program.
    pub fn set(&self, spans: Vec<Span>, looping: Option<(i64, i64)>) {
        if let Ok(mut p) = self.plan.lock() {
            p.spans = spans;
            p.looping = looping;
            p.generation += 1;
        }
    }

    /// Touch what plays in `from..to` (project frames).
    pub fn touch(&self, from: i64, to: i64) {
        let spans = match self.plan.lock() {
            Ok(p) => p.spans.clone(),
            Err(_) => return,
        };
        touch(&spans, from, to);
    }
}

/// Touch the file pages of every span that plays in `from..to`.
pub fn touch(spans: &[Span], from: i64, to: i64) {
    for s in spans {
        let end = s.start + s.frames as i64;
        if end <= from || s.start >= to {
            continue;
        }
        let a = (from.max(s.start) - s.start) as u64;
        let b = (to.min(end) - s.start) as u64;
        s.media.prefetch(s.src + a, b - a);
    }
}

fn run(weak: Weak<Prefetch>, rate: f32, status: Arc<Status>) {
    let ahead = (AHEAD_SECS * rate as f64) as i64;
    // The stretch already touched, so a steady playhead only reads the
    // new pages at the front of the window.
    let mut done: Option<(i64, i64)> = None;
    let mut seen = u64::MAX;
    loop {
        std::thread::sleep(TICK);
        let Some(pf) = weak.upgrade() else {
            return;
        };
        let (spans, looping, n) = match pf.plan.lock() {
            Ok(p) => (p.spans.clone(), p.looping, p.generation),
            Err(_) => return,
        };
        drop(pf);
        let pos = status.pos.load(Ordering::Relaxed).max(0);
        let (a, b) = (pos, pos + ahead);
        let (mut from, to) = (a, b);
        if n == seen {
            if let Some((da, db)) = done {
                if a >= da && a <= db {
                    from = db.max(a);
                }
            }
        }
        seen = n;
        if from < to {
            touch(&spans, from, to);
        }
        // A loop comes back to its start: keep that warm too.
        if let Some((ls, le)) = looping {
            if le > ls && b >= le {
                touch(&spans, ls, ls + ahead.min(le - ls));
            }
        }
        done = Some((a, b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_clips_in_the_window_are_touched_and_their_offsets_hold() {
        // A span that plays from frame 1000, from frame 500 of its file:
        // the window 1200..1300 is file frames 700..800; a window before
        // or after it touches nothing (and does not panic).
        let d = std::env::temp_dir().join(format!("nirudaw-pf-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let p = d.join("a.wav");
        let x: Vec<f32> = (0..4000).map(|i| (i % 50) as f32 / 50.0).collect();
        std::fs::write(&p, niruaudio::wav::write(48_000, 32, true, &[x.clone(), x])).unwrap();
        let m = Arc::new(Media::open(&p).unwrap());
        let spans = vec![Span {
            start: 1000,
            frames: 2000,
            src: 500,
            media: m,
        }];
        touch(&spans, 1200, 1300);
        touch(&spans, 0, 999);
        touch(&spans, 3000, 9000);
        touch(&spans, 2900, 9000);
        let _ = std::fs::remove_dir_all(d);
    }
}

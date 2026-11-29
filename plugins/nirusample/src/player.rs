//! The preview player on the audio thread: plays a clip (an effect
//! preview, the selection, a library entry, a take) once or looped, mixed
//! into the instrument's output after its own effects. The clip comes
//! through the same mailbox as the samples (the old clip goes back and is
//! freed off the audio thread); start, stop and the position are atomics.
use crate::sample::Mailbox;
use niruaudio::shared::AtomicF32;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Interleaved stereo at the host rate.
pub struct Clip {
    pub data: Vec<f32>,
    pub frames: usize,
    /// Where the clip sits in the sample (frames), for the playhead.
    pub offset: usize,
    pub looped: bool,
    pub gain: f32,
}

impl Clip {
    pub fn new(ch: &[Vec<f32>], offset: usize, looped: bool, gain: f32) -> Clip {
        let frames = ch.first().map_or(0, Vec::len);
        let mut data = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let l = ch[0][i];
            let r = ch.get(1).map_or(l, |c| c[i]);
            data.push(l);
            data.push(r);
        }
        Clip {
            data,
            frames,
            offset,
            looped,
            gain,
        }
    }
}

/// What the editor and the audio thread share about the player.
#[derive(Default)]
pub struct Link {
    pub mail: Mailbox<Clip>,
    /// Bumped by the editor to stop.
    pub stop: AtomicU32,
    pub playing: AtomicBool,
    /// The playhead in sample frames (offset + position), -1 when stopped.
    pub pos: AtomicF32,
    /// Bumped by the audio thread whenever playback starts or ends.
    pub gen: AtomicU64,
}

impl Link {
    /// Editor or worker: play `clip` from its start.
    pub fn play(&self, clip: Clip) {
        self.mail.post(Some(Box::new(clip)));
    }

    pub fn stop(&self) {
        self.stop.fetch_add(1, Ordering::Release);
        self.mail.post(None);
    }

    /// Worker: free what the audio thread handed back.
    pub fn collect(&self) {
        self.mail.collect();
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Acquire) || self.mail.pending()
    }
}

/// The audio thread's side.
pub struct Player {
    clip: Option<Box<Clip>>,
    at: usize,
    stop_seen: u32,
    /// A short fade at the start and when stopped (no clicks).
    fade: f32,
    fade_step: f32,
    stopping: bool,
}

impl Player {
    pub fn new(sr: f32) -> Player {
        Player {
            clip: None,
            at: 0,
            stop_seen: 0,
            fade: 0.0,
            fade_step: 1.0 / (0.004 * sr.max(1000.0)),
            stopping: false,
        }
    }

    pub fn active(&self) -> bool {
        self.clip.is_some() && !self.stopping
    }

    /// Mix the clip into `l` and `r`.
    pub fn process(&mut self, link: &Link, l: &mut [f32], r: &mut [f32]) {
        let s = link.stop.load(Ordering::Acquire);
        if s != self.stop_seen {
            self.stop_seen = s;
            self.stopping = true;
        }
        if link.mail.pending() {
            if self.clip.is_none() || self.fade <= 0.0 {
                if link.mail.take(&mut self.clip) {
                    self.at = 0;
                    self.fade = 0.0;
                    self.stopping = false;
                    link.gen.fetch_add(1, Ordering::Release);
                }
            } else {
                // A new clip (or a stop) waits: fade this one out first.
                self.stopping = true;
            }
        }
        let Some(c) = self.clip.as_ref() else {
            link.playing.store(false, Ordering::Release);
            link.pos.set(-1.0);
            return;
        };
        let mut ended = false;
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            if self.stopping {
                self.fade -= self.fade_step;
                if self.fade <= 0.0 {
                    self.fade = 0.0;
                    ended = true;
                    break;
                }
            } else if self.fade < 1.0 {
                self.fade = (self.fade + self.fade_step).min(1.0);
            }
            if self.at >= c.frames {
                if c.looped && c.frames > 0 {
                    self.at = 0;
                } else {
                    ended = true;
                    break;
                }
            }
            let g = c.gain * self.fade;
            *a += c.data[2 * self.at] * g;
            *b += c.data[2 * self.at + 1] * g;
            self.at += 1;
        }
        if ended {
            // Kept (not freed here) until the next clip replaces it; the
            // worker posts None on stop, which hands it back.
            self.stopping = false;
            self.at = c.frames;
            if !c.looped || self.fade <= 0.0 {
                let was = link.playing.swap(false, Ordering::AcqRel);
                if was {
                    link.gen.fetch_add(1, Ordering::Release);
                }
                link.pos.set(-1.0);
                // Hold the clip silent: a stopped looped clip must not
                // start again.
                self.stopping = true;
                self.fade = 0.0;
            }
            return;
        }
        link.playing.store(true, Ordering::Release);
        link.pos.set((c.offset + self.at) as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(p: &mut Player, link: &Link, n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        p.process(link, &mut l, &mut r);
        (l, r)
    }

    #[test]
    fn plays_once_then_stops() {
        let link = Link::default();
        let mut p = Player::new(48000.0);
        link.play(Clip::new(&[vec![0.5; 1000]], 100, false, 1.0));
        let (l, r) = run(&mut p, &link, 600);
        assert!(l[300] > 0.49 && r[300] > 0.49, "{}", l[300]);
        assert!(l[0] < 0.01, "fades in");
        assert!(link.is_playing());
        assert_eq!(link.pos.get(), 700.0);
        let (l, _) = run(&mut p, &link, 600);
        assert!(l[300] > 0.49 && l[500] == 0.0);
        let (l, _) = run(&mut p, &link, 64);
        assert!(l.iter().all(|v| *v == 0.0));
        assert!(!link.is_playing());
        assert_eq!(link.pos.get(), -1.0);
    }

    #[test]
    fn loops_until_stopped() {
        let link = Link::default();
        let mut p = Player::new(48000.0);
        link.play(Clip::new(&[vec![0.5; 100], vec![0.25; 100]], 0, true, 1.0));
        for _ in 0..10 {
            run(&mut p, &link, 256);
        }
        let (l, r) = run(&mut p, &link, 256);
        assert!(l.iter().all(|v| (*v - 0.5).abs() < 1e-6));
        assert!(r.iter().all(|v| (*v - 0.25).abs() < 1e-6));
        link.stop();
        let (l, _) = run(&mut p, &link, 512);
        assert!(l[400] == 0.0, "stopped");
        let (l, _) = run(&mut p, &link, 512);
        assert!(l.iter().all(|v| *v == 0.0));
        link.collect();
    }
}

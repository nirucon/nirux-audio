//! The header tuner (1.4.1): while the transport stands still, an armed
//! audio track's input is read by NIRUTUNER's pitch detector and its
//! header shows the note and how far off it is.
//!
//! The audio thread only copies the inputs into rings of atomics made on
//! the control thread (no allocation, no lock); the control thread runs
//! the detectors on what came in since it last looked. With nothing armed
//! there is no tap and nothing runs.
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Frames per ring (a power of two; about 0.34 s at 48 kHz).
pub const RING: usize = 1 << 14;
/// At most this many tracks have a tuner at once.
pub const MAX_TUNERS: usize = 4;
/// A reading older than this is not shown.
const FRESH: Duration = Duration::from_millis(350);

/// The inputs copied for the tuners: one ring per (track, device channel).
pub struct TunerTap {
    pub inputs: Vec<(u32, usize)>,
    rings: Vec<Box<[AtomicU32]>>,
    written: AtomicU64,
}

impl TunerTap {
    pub fn new(inputs: Vec<(u32, usize)>) -> TunerTap {
        let rings = inputs
            .iter()
            .map(|_| (0..RING).map(|_| AtomicU32::new(0)).collect())
            .collect();
        TunerTap {
            inputs,
            rings,
            written: AtomicU64::new(0),
        }
    }

    /// The audio thread: `len` frames of the device inputs `ins`.
    #[inline]
    pub fn push(&self, ins: &[&[f32]], len: usize) {
        let w = self.written.load(Ordering::Relaxed);
        for (k, &(_, ch)) in self.inputs.iter().enumerate() {
            let ring = &self.rings[k];
            match ins.get(ch) {
                Some(s) if s.len() >= len => {
                    for (i, v) in s[..len].iter().enumerate() {
                        ring[(w as usize + i) & (RING - 1)].store(v.to_bits(), Ordering::Relaxed);
                    }
                }
                _ => {
                    for i in 0..len {
                        ring[(w as usize + i) & (RING - 1)].store(0, Ordering::Relaxed);
                    }
                }
            }
        }
        self.written.store(w + len as u64, Ordering::Release);
    }

    // 1.5.1 di
    /// Frames written so far (SOUNDCHECK reads the rings too).
    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Acquire)
    }

    /// Frame `f` of ring `k` (valid while less than `RING` behind).
    pub fn at(&self, k: usize, f: u64) -> f32 {
        f32::from_bits(self.rings[k][f as usize & (RING - 1)].load(Ordering::Relaxed))
    }
}

/// The control thread's half: the detectors and their last readings.
pub struct Tuners {
    pub tap: std::sync::Arc<TunerTap>,
    det: Vec<nirutuner::detect::Detector>,
    read: u64,
    last: Vec<Option<(Instant, f64)>>,
}

impl Tuners {
    pub fn new(tap: std::sync::Arc<TunerTap>, rate: f32) -> Tuners {
        let n = tap.inputs.len();
        Tuners {
            det: (0..n)
                .map(|_| nirutuner::detect::Detector::new(rate))
                .collect(),
            read: tap.written.load(Ordering::Acquire),
            last: vec![None; n],
            tap,
        }
    }

    /// Run the detectors over what came in.
    pub fn tick(&mut self) {
        let w = self.tap.written.load(Ordering::Acquire);
        // Behind by more than a ring (a long stall): start from half a
        // ring back.
        if w.saturating_sub(self.read) > RING as u64 - 1024 {
            self.read = w - RING as u64 / 2;
        }
        let now = Instant::now();
        for (k, d) in self.det.iter_mut().enumerate() {
            let ring = &self.tap.rings[k];
            for f in self.read..w {
                let x = f32::from_bits(ring[f as usize & (RING - 1)].load(Ordering::Relaxed));
                if d.push(x) {
                    let r = d.out;
                    if r.voiced && r.hz > 0.0 && r.rms > 1e-3 {
                        self.last[k] = Some((now, r.hz));
                    }
                }
            }
        }
        self.read = w;
    }

    /// The readings to show: (track, note name, cents).
    pub fn reads(&self) -> Vec<crate::ipc::TunerRead> {
        let now = Instant::now();
        self.tap
            .inputs
            .iter()
            .zip(&self.last)
            .filter_map(|(&(track, _), l)| {
                let (at, hz) = (*l)?;
                (now.duration_since(at) < FRESH).then(|| reading(track, hz))
            })
            .collect()
    }
}

/// A frequency as the nearest equal-tempered note (A4 = 440 Hz) and the
/// cents from it, rounded to whole cents.
pub fn reading(track: u32, hz: f64) -> crate::ipc::TunerRead {
    let m = nirutuner::tunings::midi_of(hz as f32, 440.0);
    let n = m.round();
    crate::ipc::TunerRead {
        track,
        note: nirutuner::tunings::note_name(n as i32),
        cents: ((m - n) * 100.0).round().clamp(-50.0, 50.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn the_tap_reads_a_low_e_from_the_ring() {
        let tap = Arc::new(TunerTap::new(vec![(7, 1)]));
        let mut t = Tuners::new(tap.clone(), 48000.0);
        let hz = 82.41f64 * 2f64.powf(12.0 / 1200.0);
        let mut ph = 0.0f64;
        let silent = vec![0.0f32; 256];
        for _ in 0..(48000 / 256) {
            let mut s = vec![0.0f32; 256];
            for v in s.iter_mut() {
                *v = (ph.sin() * 0.4) as f32;
                ph += std::f64::consts::TAU * hz / 48000.0;
            }
            tap.push(&[&silent, &s], 256);
            t.tick();
        }
        let r = t.reads();
        assert_eq!(r.len(), 1, "a reading for the track");
        assert_eq!(r[0].track, 7);
        assert_eq!(r[0].note, "E2");
        assert!((r[0].cents - 12.0).abs() <= 1.0, "{} cents", r[0].cents);
    }

    #[test]
    fn silence_shows_no_reading() {
        let tap = Arc::new(TunerTap::new(vec![(1, 0)]));
        let mut t = Tuners::new(tap.clone(), 48000.0);
        let s = vec![0.0f32; 512];
        for _ in 0..100 {
            tap.push(&[&s], 512);
            t.tick();
        }
        assert!(t.reads().is_empty());
    }
}

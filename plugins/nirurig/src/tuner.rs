//! The tuner: the audio thread writes the input, low-passed and
//! decimated to about 12 kHz, into a ring in the scope; the editor finds
//! the pitch there (YIN) at its frame rate. The audio thread does nothing
//! more than the tap.
use crate::engine::{SC_TUNE_RATE, SC_TUNE_W, TUNE0, TUNE_LEN};
use niruaudio::shared::Shared;

pub const NOTES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// A pitch reading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub hz: f32,
    /// The nearest note (MIDI number) and how far off, in cents.
    pub note: i32,
    pub cents: f32,
}

impl Reading {
    pub fn name(&self) -> &'static str {
        NOTES[self.note.rem_euclid(12) as usize]
    }
    pub fn octave(&self) -> i32 {
        self.note.div_euclid(12) - 1
    }
}

/// The pitch of `x` at `rate` (YIN, 28 Hz to 1.2 kHz), or None when it is
/// too quiet or not pitched.
pub fn detect(x: &[f32], rate: f32) -> Option<Reading> {
    let n = x.len();
    let rms = (x.iter().map(|v| v * v).sum::<f32>() / n.max(1) as f32).sqrt();
    if rms < 5e-4 {
        return None;
    }
    let tmin = ((rate / 1200.0) as usize).max(2);
    let tmax = ((rate / 28.0) as usize).min(n / 2);
    if tmax <= tmin + 2 {
        return None;
    }
    let w = n - tmax;
    let mut d = vec![0.0f32; tmax + 1];
    for (tau, dv) in d.iter_mut().enumerate().skip(1) {
        let mut s = 0.0f32;
        for j in 0..w {
            let e = x[j] - x[j + tau];
            s += e * e;
        }
        *dv = s;
    }
    // Cumulative mean normalised difference.
    let mut cm = vec![1.0f32; tmax + 1];
    let mut run = 0.0f32;
    for tau in 1..=tmax {
        run += d[tau];
        cm[tau] = if run > 0.0 {
            d[tau] * tau as f32 / run
        } else {
            1.0
        };
    }
    let mut best = None;
    let mut tau = tmin;
    while tau < tmax {
        if cm[tau] < 0.15 {
            while tau + 1 < tmax && cm[tau + 1] < cm[tau] {
                tau += 1;
            }
            best = Some(tau);
            break;
        }
        tau += 1;
    }
    let t = best?;
    // Parabolic interpolation around the dip.
    let (a, b, c) = (cm[t - 1], cm[t], cm[t + 1]);
    let den = a - 2.0 * b + c;
    let shift = if den.abs() > 1e-9 {
        0.5 * (a - c) / den
    } else {
        0.0
    };
    let hz = rate / (t as f32 + shift.clamp(-1.0, 1.0));
    let m = 69.0 + 12.0 * (hz / 440.0).log2();
    let note = m.round() as i32;
    Some(Reading {
        hz,
        note,
        cents: (m - note as f32) * 100.0,
    })
}

/// The newest `n` samples of the ring, oldest first.
pub fn read_ring(shared: &Shared, n: usize) -> Vec<f32> {
    let w = shared.scope[SC_TUNE_W].get().max(0.0) as usize % TUNE_LEN;
    let n = n.min(TUNE_LEN);
    (0..n)
        .map(|k| shared.scope[TUNE0 + (w + TUNE_LEN - n + k) % TUNE_LEN].get())
        .collect()
}

/// What the tuner shows now.
pub fn reading(shared: &Shared) -> Option<Reading> {
    let rate = shared.scope[SC_TUNE_RATE].get();
    if rate < 1000.0 {
        return None;
    }
    detect(&read_ring(shared, 1400), rate)
}

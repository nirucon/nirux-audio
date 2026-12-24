//! SOUNDCHECK (1.5.1): play for about ten seconds as loud as you will in
//! the song, and NIRUDAW says how to set the preamp's gain in plain words.
//!
//! The audio thread copies the device inputs of the checked tracks into
//! rings (the header tuner's `TunerTap`: atomics, no lock, no allocation).
//! The control thread reads them into a [`Meter`] per track: the sample
//! peak, the true peak (4x oversampled, `engine::dsp::TruePeak`), the
//! average (RMS over the 100 ms windows with playing in them, so pauses
//! between phrases do not pull it down) and clipped samples. The advice
//! aims the true peak at -12 dBFS: between -15 and -9 is good, which
//! leaves 9 dB or more for the loudest moment of a real take; above that
//! it says how much to turn down, below how much to turn up, rounded to
//! whole dB. A clipped input says to turn down at least 12 dB and check
//! again, since how far over it went cannot be known.
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::engine::dsp::TruePeak;
use crate::engine::tuner::TunerTap;

/// How long a check listens.
pub const CHECK_SECS: f32 = 10.0;
/// The true peak aimed at (dBFS).
pub const TARGET_DB: f32 = -12.0;
/// Peaks in this range need no change.
pub const GOOD_LO: f32 = -15.0;
pub const GOOD_HI: f32 = -9.0;
/// Above this, the headroom is too small for a real take.
pub const HOT_DB: f32 = -6.0;
/// Below this nothing is coming in.
pub const SILENT_DB: f32 = -60.0;
/// A window this loud counts as playing for the average.
const ACTIVE_DB: f32 = -50.0;
/// A sample this close to full scale counts as clipped.
const CLIP: f32 = 0.999;
const WIN_MS: f32 = 100.0;
/// At most this many tracks are checked at once.
pub const MAX_TRACKS: usize = 8;

/// The verdict of a check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Still listening (no reading yet).
    #[default]
    Listening,
    NoSignal,
    TooQuiet,
    Good,
    TooHot,
    Clipped,
}

/// One track's reading (live while the check runs, final after).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub track: u32,
    pub peak_db: f32,
    pub true_peak_db: f32,
    /// The RMS of the windows with playing in them (dBFS).
    pub avg_db: f32,
    /// Peak to average (dB).
    pub crest_db: f32,
    pub clipped: u32,
    pub verdict: Verdict,
    /// The gain change advised (dB, + up, - down; 0 when good).
    pub change_db: f32,
    /// The advice in words.
    pub words: String,
}

/// What the SOUNDCHECK panel shows (`FromEngine::Soundcheck`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub running: bool,
    /// Seconds listened so far, of `total`.
    pub secs: f32,
    pub total: f32,
    pub rows: Vec<Reading>,
}

fn db(v: f64) -> f32 {
    if v <= 1e-10 {
        -200.0
    } else {
        (20.0 * v.log10()) as f32
    }
}

/// One track's measurement.
pub struct Meter {
    tp: TruePeak,
    /// Samples the oversampler has seen since a start or a jump: its
    /// first 12 outputs ring on the step from silence (about +0.7 dB on a
    /// sine) and are not counted.
    warm: usize,
    peak: f32,
    clipped: u32,
    win_len: usize,
    win_sq: f64,
    win_n: usize,
    act_sq: f64,
    act_n: u64,
    all_sq: f64,
    all_n: u64,
}

impl Meter {
    pub fn new(rate: f32) -> Meter {
        Meter {
            tp: TruePeak::new(),
            warm: 0,
            peak: 0.0,
            clipped: 0,
            win_len: ((rate * WIN_MS / 1000.0) as usize).max(1),
            win_sq: 0.0,
            win_n: 0,
            act_sq: 0.0,
            act_n: 0,
            all_sq: 0.0,
            all_n: 0,
        }
    }

    /// The input jumped (the reader fell behind): warm the oversampler up again.
    pub fn restart(&mut self) {
        self.tp = TruePeak::new();
        self.warm = 0;
    }

    /// A stretch of input (`r` the right channel, or `l` again for mono).
    pub fn push(&mut self, l: &[f32], r: &[f32]) {
        let n = l.len().min(r.len());
        let w = (12 - self.warm.min(12)).min(n);
        if w > 0 {
            self.tp.process(&l[..w], &r[..w]);
            self.tp.peak = 0.0;
            self.warm += w;
        }
        self.tp.process(&l[w..n], &r[w..n]);
        let thr = 10f64.powf(ACTIVE_DB as f64 / 10.0);
        for i in 0..l.len().min(r.len()) {
            for x in [l[i], r[i]] {
                let a = x.abs();
                self.peak = self.peak.max(a);
                if a >= CLIP {
                    self.clipped += 1;
                }
                let sq = (x as f64) * (x as f64);
                self.win_sq += sq;
                self.all_sq += sq;
            }
            self.win_n += 2;
            self.all_n += 2;
            if self.win_n >= self.win_len * 2 {
                if self.win_sq / self.win_n as f64 >= thr {
                    self.act_sq += self.win_sq;
                    self.act_n += self.win_n as u64;
                }
                self.win_sq = 0.0;
                self.win_n = 0;
            }
        }
    }

    /// The reading so far, with its advice.
    pub fn reading(&self, track: u32) -> Reading {
        let peak_db = db(self.peak as f64);
        let true_peak_db = db(self.tp.peak.max(self.peak) as f64);
        let avg = if self.act_n > 0 {
            self.act_sq / self.act_n as f64
        } else if self.all_n > 0 {
            self.all_sq / self.all_n as f64
        } else {
            0.0
        };
        let avg_db = db(avg.sqrt());
        let (verdict, change_db, words) = advise(true_peak_db, avg_db, self.clipped);
        Reading {
            track,
            peak_db,
            true_peak_db,
            avg_db,
            crest_db: if avg_db > -200.0 {
                true_peak_db - avg_db
            } else {
                0.0
            },
            clipped: self.clipped,
            verdict,
            change_db,
            words,
        }
    }
}

/// The advice for a true peak `peak` (dBFS), an average and the clipped
/// samples: the verdict, the gain change (whole dB) and the words.
pub fn advise(peak: f32, avg: f32, clipped: u32) -> (Verdict, f32, String) {
    let n = |v: f32| v.abs().round() as i32;
    if clipped > 0 || peak >= -0.1 {
        let change = TARGET_DB.min(TARGET_DB - peak).round();
        return (
            Verdict::Clipped,
            change,
            format!(
                "It clipped: turn the gain down at least {} dB, then check again",
                n(change)
            ),
        );
    }
    if peak < SILENT_DB {
        return (
            Verdict::NoSignal,
            0.0,
            "No signal: check the cable, the input and that the preamp is up".into(),
        );
    }
    let change = (TARGET_DB - peak).round();
    if peak > GOOD_HI {
        let why = if peak > HOT_DB {
            "very little headroom"
        } else {
            "a loud moment could clip"
        };
        (
            Verdict::TooHot,
            change,
            format!(
                "Too hot ({why}): turn the gain down about {} dB (peaks {:.0} dBFS)",
                n(change),
                peak
            ),
        )
    } else if peak < GOOD_LO {
        (
            Verdict::TooQuiet,
            change,
            format!(
                "Too quiet: turn the gain up about {} dB (peaks {:.0} dBFS)",
                n(change),
                peak
            ),
        )
    } else {
        (
            Verdict::Good,
            0.0,
            format!(
                "Good: peaks around {:.0} dBFS, average {:.0} dBFS. Leave the gain as it is",
                peak, avg
            ),
        )
    }
}

/// A running check on the control thread.
pub struct Check {
    pub tap: Arc<TunerTap>,
    /// (track, the tap's ring indices: one, or two for stereo).
    tracks: Vec<(u32, Vec<usize>)>,
    meters: Vec<Meter>,
    read: u64,
    started: Instant,
    last_sent: Option<Instant>,
    total: f32,
    l: Vec<f32>,
    r: Vec<f32>,
}

impl Check {
    /// A check of `tracks`: (track id, its device input channels).
    pub fn new(tracks: Vec<(u32, Vec<u16>)>, rate: f32, total: f32) -> Check {
        let mut inputs = Vec::new();
        let mut rows = Vec::new();
        for (id, chans) in tracks.into_iter().take(MAX_TRACKS) {
            let mut k = Vec::new();
            for &c in chans.iter().take(2) {
                k.push(inputs.len());
                inputs.push((id, c as usize));
            }
            if !k.is_empty() {
                rows.push((id, k));
            }
        }
        let tap = Arc::new(TunerTap::new(inputs));
        Check {
            read: tap.written(),
            tap,
            meters: rows.iter().map(|_| Meter::new(rate)).collect(),
            tracks: rows,
            started: Instant::now(),
            last_sent: None,
            total,
            l: Vec::new(),
            r: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Read what came in since the last look.
    pub fn tick(&mut self) {
        let w = self.tap.written();
        let ring = crate::engine::tuner::RING as u64;
        if w.saturating_sub(self.read) > ring - 1024 {
            self.read = w - ring / 2;
            self.meters.iter_mut().for_each(Meter::restart);
        }
        let n = (w - self.read) as usize;
        if n == 0 {
            return;
        }
        for (row, (_, ks)) in self.tracks.iter().enumerate() {
            self.l.clear();
            self.r.clear();
            for f in self.read..w {
                let a = self.tap.at(ks[0], f);
                self.l.push(a);
                self.r
                    .push(ks.get(1).map(|&k| self.tap.at(k, f)).unwrap_or(a));
            }
            self.meters[row].push(&self.l, &self.r);
        }
        self.read = w;
    }

    pub fn done(&self) -> bool {
        self.started.elapsed().as_secs_f32() >= self.total
    }

    /// Time to send the panel a new state (5 times a second).
    pub fn due(&mut self) -> bool {
        let due = self
            .last_sent
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(200));
        if due {
            self.last_sent = Some(Instant::now());
        }
        due
    }

    pub fn state(&self, running: bool) -> State {
        State {
            running,
            secs: self.started.elapsed().as_secs_f32().min(self.total),
            total: self.total,
            rows: self
                .tracks
                .iter()
                .zip(&self.meters)
                .map(|((id, _), m)| {
                    let mut r = m.reading(*id);
                    if running && r.verdict != Verdict::Clipped {
                        r.verdict = Verdict::Listening;
                    }
                    r
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48000.0;

    /// `secs` of a sine at `peak_db` (sample peak), with `gap` seconds of
    /// silence after every second of playing.
    fn sine(peak_db: f32, secs: f32, gap: f32) -> Vec<f32> {
        let a = 10f32.powf(peak_db / 20.0);
        let mut v = Vec::new();
        let mut t = 0usize;
        while (v.len() as f32) < secs * RATE {
            for _ in 0..RATE as usize {
                v.push(a * (std::f32::consts::TAU * 220.0 * t as f32 / RATE).sin());
                t += 1;
            }
            v.extend(std::iter::repeat_n(0.0, (gap * RATE) as usize));
        }
        v
    }

    fn check(x: &[f32]) -> Reading {
        let mut m = Meter::new(RATE);
        for c in x.chunks(256) {
            m.push(c, c);
        }
        m.reading(1)
    }

    #[test]
    fn the_advice_is_within_a_db_of_the_target() {
        for peak in [-30.0f32, -24.0, -20.0, -6.0, -4.0, -2.0] {
            let r = check(&sine(peak, 10.0, 0.0));
            let want = TARGET_DB - peak;
            assert!(
                (r.change_db - want).abs() <= 1.0,
                "peak {peak}: advised {} want {want} ({})",
                r.change_db,
                r.words
            );
            assert!((r.peak_db - peak).abs() < 0.1, "{} vs {peak}", r.peak_db);
            if peak < GOOD_LO {
                assert_eq!(r.verdict, Verdict::TooQuiet, "{}", r.words);
                assert!(r.words.contains("turn the gain up about"), "{}", r.words);
            } else {
                assert_eq!(r.verdict, Verdict::TooHot, "{}", r.words);
                assert!(r.words.contains("turn the gain down about"), "{}", r.words);
            }
        }
        let r = check(&sine(-16.0, 10.0, 0.0));
        assert!(r.words.contains("up about 4 dB"), "{}", r.words);
        let r = check(&sine(-8.0, 10.0, 0.0));
        assert!(r.words.contains("down about 4 dB"), "{}", r.words);
    }

    #[test]
    fn a_good_level_says_leave_it() {
        for peak in [-14.5f32, -12.0, -9.5] {
            let r = check(&sine(peak, 10.0, 0.0));
            assert_eq!(r.verdict, Verdict::Good, "{peak}: {}", r.words);
            assert_eq!(r.change_db, 0.0);
            assert!(r.words.starts_with("Good"), "{}", r.words);
        }
    }

    #[test]
    fn the_average_ignores_pauses_and_the_crest_is_a_sines() {
        let r = check(&sine(-12.0, 10.0, 1.0));
        // A sine's RMS is 3.01 dB under its peak.
        assert!((r.avg_db - (-15.01)).abs() < 0.3, "avg {}", r.avg_db);
        assert!((r.crest_db - 3.01).abs() < 0.3, "crest {}", r.crest_db);
    }

    #[test]
    fn the_true_peak_sees_between_the_samples() {
        // A sine at a quarter of the rate, sampled at 45 degrees: the
        // samples peak 3 dB under the wave.
        let a = 10f32.powf(-10.0 / 20.0);
        let x: Vec<f32> = (0..(RATE as usize * 2))
            .map(|i| {
                a * (std::f32::consts::TAU * 0.25 * i as f32 + std::f32::consts::FRAC_PI_4).sin()
            })
            .collect();
        let r = check(&x);
        assert!(
            r.true_peak_db > r.peak_db + 2.0,
            "{} vs {}",
            r.true_peak_db,
            r.peak_db
        );
        assert!((r.true_peak_db - (-10.0)).abs() < 0.6, "{}", r.true_peak_db);
    }

    #[test]
    fn a_sine_that_starts_mid_wave_reads_its_true_peak() {
        // The tap starts on a step from silence; the step must not ring
        // into the true peak (it read 0.7 dB hot before the warm up).
        let a = 0.1f32;
        let x: Vec<f32> = (0..(RATE as usize * 2))
            .map(|i| a * (std::f32::consts::TAU * 220.0 * i as f32 / RATE + 1.2).sin())
            .collect();
        let r = check(&x);
        assert!(
            (r.true_peak_db - (-20.0)).abs() < 0.05,
            "{}",
            r.true_peak_db
        );
    }

    #[test]
    fn clipping_is_a_clear_warning() {
        let mut x = sine(-3.0, 5.0, 0.0);
        for v in x.iter_mut() {
            *v = (*v * 2.0).clamp(-1.0, 1.0);
        }
        let r = check(&x);
        assert_eq!(r.verdict, Verdict::Clipped);
        assert!(r.clipped > 0);
        assert!(r.change_db <= -12.0);
        assert!(r.words.starts_with("It clipped"), "{}", r.words);
    }

    #[test]
    fn silence_says_no_signal() {
        let r = check(&vec![0.0; RATE as usize * 3]);
        assert_eq!(r.verdict, Verdict::NoSignal);
        assert!(r.words.contains("No signal"), "{}", r.words);
    }

    #[test]
    fn the_check_reads_the_rings_per_track() {
        let mut c = Check::new(vec![(4, vec![0]), (9, vec![1, 2])], RATE, 10.0);
        let a = sine(-20.0, 1.0, 0.0);
        let b = sine(-6.0, 1.0, 0.0);
        for (ca, cb) in a.chunks(256).zip(b.chunks(256)) {
            c.tap.push(&[ca, cb, cb], ca.len());
            c.tick();
        }
        let s = c.state(false);
        assert_eq!(s.rows.len(), 2);
        assert_eq!(s.rows[0].track, 4);
        assert!((s.rows[0].peak_db + 20.0).abs() < 0.1, "{:?}", s.rows[0]);
        assert!((s.rows[1].peak_db + 6.0).abs() < 0.1, "{:?}", s.rows[1]);
        assert_eq!(s.rows[1].verdict, Verdict::TooHot);
        // While it runs the verdict waits (clipping shows at once).
        assert!(c
            .state(true)
            .rows
            .iter()
            .all(|r| r.verdict == Verdict::Listening));
    }
}

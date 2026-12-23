//! The loopback self-test (1.5.0): the signals it plays, how it measures
//! what comes back, and its report. A cable from a device output to an
//! input; NIRUDAW plays known signals and records them back through its
//! own recording path (`control::loopback` drives an engine), then checks
//! the round trip, where recordings land, punch boundaries, crossfades,
//! polarity and the phase of grouped tracks. See docs/NIRUDAW.md,
//! "Loopback test".
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A recording is lined up when it lands this close to the timeline
/// (frames).
pub const ALIGN_FRAMES: i64 = 1;
/// The latency runs agree to within this (frames).
pub const SPREAD_FRAMES: u32 = 1;
/// How far a recording is looked for around where it should be (s).
pub const SEARCH_SECS: f64 = 0.05;
/// Quieter than this, nothing came back (dBFS peak).
pub const NO_SIGNAL_DB: f32 = -60.0;
/// A return quieter than this works but is worth turning up (dB).
pub const QUIET_DB: f32 = -30.0;
/// Peaks at or above this clip.
pub const CLIP_PEAK: f32 = 0.98;
/// Around a punch boundary the difference to the expected signal may be
/// at most this much above the difference elsewhere (dB), unless it is
/// below `XF_FLOOR_DB` anyway.
pub const XF_RISE_DB: f32 = 6.0;
pub const XF_FLOOR_DB: f32 = -40.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Pass,
    Fail,
    /// It works, but something is worth a look.
    Warn,
    /// Not tested (a second cable missing, an earlier step failed).
    Skip,
}

impl Verdict {
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
            Verdict::Warn => "WARN",
            Verdict::Skip => "SKIP",
        }
    }
}

/// One line of the report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub verdict: Verdict,
    /// What was measured.
    pub value: String,
    /// What it had to be.
    pub limit: String,
    /// What to do about it (or why it was skipped).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Check {
    pub fn new(name: &str, verdict: Verdict, value: String, limit: &str, note: &str) -> Check {
        Check {
            name: name.into(),
            verdict,
            value,
            limit: limit.into(),
            note: note.into(),
        }
    }
}

/// The whole test's result (saved as text and JSON).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub version: String,
    /// "YYYYMMDD-HHMMSS".
    pub when: String,
    pub device: String,
    pub backend: String,
    pub rate: u32,
    pub buffer: u32,
    /// Device channels, 0-based.
    pub out: u32,
    pub input: u32,
    #[serde(default)]
    pub out2: Option<u32>,
    #[serde(default)]
    pub input2: Option<u32>,
    /// Each latency run (None: nothing clear came back).
    #[serde(default)]
    pub latencies: Vec<Option<u32>>,
    /// The round trip found (frames), or given with `--latency`.
    #[serde(default)]
    pub latency: Option<u32>,
    /// The round trip the device profile had before the test.
    #[serde(default)]
    pub stored: Option<u32>,
    /// The mix's own delay recordings are moved by as well (frames).
    #[serde(default)]
    pub mix_delay: u32,
    #[serde(default)]
    pub checks: Vec<Check>,
    pub pass: bool,
    /// Nothing came back at all (no cable, the input turned down).
    #[serde(default)]
    pub no_signal: bool,
    /// The test could not run (no device, no such channel).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// Where the report was saved.
    #[serde(default)]
    pub files: Vec<String>,
}

impl Report {
    /// Decide the result: passed when nothing failed and it ran.
    pub fn finish(&mut self) {
        self.pass = self.error.is_empty()
            && !self.no_signal
            && !self.checks.is_empty()
            && self.checks.iter().all(|c| c.verdict != Verdict::Fail);
    }

    /// The process exit code: 0 passed, 1 a check failed, 3 nothing came
    /// back, 2 it could not run.
    pub fn exit_code(&self) -> i32 {
        if !self.error.is_empty() {
            2
        } else if self.no_signal {
            3
        } else if self.pass {
            0
        } else {
            1
        }
    }

    fn ms(&self, f: f64) -> f64 {
        f * 1000.0 / self.rate.max(1) as f64
    }

    /// The report as text.
    pub fn text(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!(
            "NIRUDAW {} loopback test, {}\n",
            self.version, self.when
        ));
        s.push_str(&format!(
            "Device: {} ({}), {} Hz, buffer {}\n",
            self.device, self.backend, self.rate, self.buffer
        ));
        s.push_str(&format!(
            "Cable: OUT {} -> IN {}",
            self.out + 1,
            self.input + 1
        ));
        if let (Some(o), Some(i)) = (self.out2, self.input2) {
            s.push_str(&format!(", second cable: OUT {} -> IN {}", o + 1, i + 1));
        }
        s.push('\n');
        if let Some(l) = self.latency {
            s.push_str(&format!(
                "Round trip: {l} frames ({:.2} ms)",
                self.ms(l as f64)
            ));
            match self.stored {
                Some(st) if st == l => s.push_str(", the same as stored"),
                Some(st) => s.push_str(&format!(", stored was {st} frames")),
                None => s.push_str(", none was stored"),
            }
            s.push('\n');
        }
        if self.mix_delay > 0 {
            s.push_str(&format!(
                "The mix's own delay: {} frames ({:.2} ms)\n",
                self.mix_delay,
                self.ms(self.mix_delay as f64)
            ));
        }
        s.push('\n');
        if !self.error.is_empty() {
            s.push_str(&format!("ERROR  {}\n", self.error));
        }
        let w = self.checks.iter().map(|c| c.name.len()).max().unwrap_or(8);
        for c in &self.checks {
            s.push_str(&format!(
                "{:<4}  {:<w$}  {}   (limit: {})\n",
                c.verdict.word(),
                c.name,
                c.value,
                c.limit,
            ));
            if !c.note.is_empty() {
                s.push_str(&format!("      {:<w$}  {}\n", "", c.note));
            }
        }
        s.push_str(&format!(
            "\nRESULT: {}\n",
            if self.pass {
                "PASS"
            } else if self.no_signal {
                "FAIL (nothing came back: check the cable and the input gain)"
            } else {
                "FAIL"
            }
        ));
        for f in &self.files {
            s.push_str(&format!("Saved: {f}\n"));
        }
        s
    }
}

/// What the UI shows of the test (`FromEngine::Loopback`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LoopbackState {
    pub running: bool,
    /// The step running now ("Measuring the round trip 2 of 5").
    #[serde(default)]
    pub step: String,
    #[serde(default)]
    pub report: Option<Report>,
    /// The round trip stored for the device in use (frames).
    #[serde(default)]
    pub stored: Option<u32>,
    #[serde(default)]
    pub rate: u32,
}

/// Where reports go: `$XDG_DATA_HOME/nirudaw/loopback` (else
/// ~/.local/share/nirudaw/loopback).
pub fn report_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
        return PathBuf::from(d).join("nirudaw").join("loopback");
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".local/share/nirudaw/loopback")
}

/// A file name part from a device name ("UMC1820", "null").
pub fn file_part(s: &str) -> String {
    let v: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let v = v.trim_matches('-').to_string();
    if v.is_empty() {
        "device".into()
    } else {
        v.chars().take(40).collect()
    }
}

// ---------------------------------------------------------------- signals

/// The test signal: noise from 100 Hz to 4 kHz at -20 dBFS RMS with 5 ms
/// fades. Band-limited so converter filters and DC blocking change
/// little but the phase; noise so it lines up at one lag only.
pub fn test_noise(rate: u32, frames: usize, seed: u32) -> Vec<f32> {
    let r = rate.max(1) as f32;
    let mut s = seed | 1;
    let mut rnd = move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    let lp = 1.0 - (-std::f32::consts::TAU * 4000.0 / r).exp();
    let hp = (-std::f32::consts::TAU * 100.0 / r).exp();
    let (mut a, mut b, mut h, mut prev) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut v: Vec<f32> = (0..frames)
        .map(|_| {
            a += lp * (rnd() - a);
            b += lp * (a - b);
            h = hp * (h + b - prev);
            prev = b;
            h
        })
        .collect();
    let rms = (v.iter().map(|x| x * x).sum::<f32>() / frames.max(1) as f32).sqrt();
    if rms > 0.0 {
        let g = 0.1 / rms;
        v.iter_mut().for_each(|x| *x *= g);
    }
    let fade = ((r * 0.005) as usize).min(frames / 2);
    for k in 0..fade {
        let g = k as f32 / fade as f32;
        v[k] *= g;
        let n = frames - 1 - k;
        v[n] *= g;
    }
    v
}

// ---------------------------------------------------------------- measuring

/// Peak in dBFS (-144 for silence).
pub fn peak_db(x: &[f32]) -> f32 {
    let p = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    db(p)
}

pub fn db(v: f32) -> f32 {
    if v <= 1e-7 {
        -144.0
    } else {
        20.0 * v.log10()
    }
}

fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len() as f64).sqrt() as f32
}

/// How `got` lines up with `reference` over frames `from..to`: the lag
/// (got[k] is reference[k - lag]) within `max_lag`, the normalised
/// correlation there (negative: inverted) and the gain. None when there
/// is nothing clear (silence, no likeness).
pub fn align(
    reference: &[f32],
    got: &[f32],
    from: usize,
    to: usize,
    max_lag: usize,
) -> Option<(i64, f32, f32)> {
    let to = to.min(got.len());
    if to <= from {
        return None;
    }
    let g = &got[from..to];
    let eg: f64 = g.iter().map(|v| (*v as f64).powi(2)).sum();
    if eg <= 1e-12 {
        return None;
    }
    let at = |k: i64| -> f32 {
        if k < 0 {
            0.0
        } else {
            reference.get(k as usize).copied().unwrap_or(0.0)
        }
    };
    let m = max_lag as i64;
    let mut best = (0i64, 0.0f64, 0.0f64);
    for lag in -m..=m {
        let mut s = 0.0f64;
        let mut er = 0.0f64;
        for (i, y) in g.iter().enumerate() {
            let x = at(from as i64 + i as i64 - lag) as f64;
            s += x * *y as f64;
            er += x * x;
        }
        if er <= 1e-12 {
            continue;
        }
        let c = s / (er * eg).sqrt();
        if c.abs() > best.1.abs() {
            best = (lag, c, s / er);
        }
    }
    (best.1.abs() > 0.3).then_some((best.0, best.1 as f32, best.2 as f32))
}

/// The difference between `got` and `gain` times `reference` (aligned).
pub fn residual(reference: &[f32], got: &[f32], gain: f32) -> Vec<f32> {
    got.iter()
        .enumerate()
        .map(|(k, y)| y - gain * reference.get(k).copied().unwrap_or(0.0))
        .collect()
}

/// The difference to the expected signal near punch `boundaries` (within
/// `half` frames) and elsewhere in `from..to`, in dB against the expected
/// signal's level: (near, elsewhere).
pub fn boundary_residual(
    reference: &[f32],
    got: &[f32],
    gain: f32,
    from: usize,
    to: usize,
    boundaries: &[usize],
    half: usize,
) -> (f32, f32) {
    let to = to.min(got.len()).min(reference.len());
    let res = residual(reference, got, gain);
    let level = rms(&reference[from.min(to)..to]) * gain.abs();
    let mut near = Vec::new();
    let mut far = Vec::new();
    for (k, r) in res.iter().enumerate().take(to).skip(from) {
        if boundaries.iter().any(|b| k.abs_diff(*b) <= half) {
            near.push(*r);
        } else {
            far.push(*r);
        }
    }
    let rel = |x: &[f32]| db(rms(x) / level.max(1e-9));
    (rel(&near), rel(&far))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delayed(x: &[f32], d: i64, g: f32) -> Vec<f32> {
        (0..x.len() as i64)
            .map(|k| {
                let i = k - d;
                if i < 0 {
                    0.0
                } else {
                    g * x.get(i as usize).copied().unwrap_or(0.0)
                }
            })
            .collect()
    }

    #[test]
    fn the_noise_is_band_limited_and_at_its_level() {
        let n = test_noise(48_000, 48_000, 7);
        let r = rms(&n[2400..45600]);
        assert!((db(r) + 20.0).abs() < 0.5, "{}", db(r));
        assert!(n[0].abs() < 1e-6);
        assert_ne!(test_noise(48_000, 100, 1), test_noise(48_000, 100, 2));
    }

    #[test]
    fn lag_polarity_and_gain_are_found() {
        let n = test_noise(48_000, 48_000, 3);
        for (d, g) in [(0i64, 1.0f32), (1, 0.5), (-3, 0.2), (37, -0.7)] {
            let y = delayed(&n, d, g);
            let (lag, c, gain) = align(&n, &y, 10_000, 34_000, 100).unwrap();
            assert_eq!(lag, d);
            assert_eq!(c < 0.0, g < 0.0);
            assert!((gain - g).abs() < 1e-3, "{gain} {g}");
        }
        assert!(align(&n, &vec![0.0; 48_000], 10_000, 34_000, 100).is_none());
    }

    #[test]
    fn a_click_at_a_boundary_shows_and_a_clean_one_does_not() {
        let n = test_noise(48_000, 48_000, 5);
        let mut y = delayed(&n, 0, 0.5);
        let (near, far) = boundary_residual(&n, &y, 0.5, 1000, 47_000, &[24_000], 480);
        assert!(near < -100.0 && far < -100.0);
        for v in &mut y[24_000..24_010] {
            *v += 0.05;
        }
        let (near, far) = boundary_residual(&n, &y, 0.5, 1000, 47_000, &[24_000], 480);
        assert!(
            near > far + XF_RISE_DB && near > XF_FLOOR_DB,
            "{near} {far}"
        );
    }

    #[test]
    fn a_report_passes_only_without_failures() {
        let mut r = Report {
            rate: 48_000,
            ..Default::default()
        };
        r.finish();
        assert!(!r.pass);
        r.checks
            .push(Check::new("A", Verdict::Pass, "0".into(), "1", ""));
        r.checks
            .push(Check::new("B", Verdict::Skip, "-".into(), "-", "one cable"));
        r.finish();
        assert!(r.pass && r.exit_code() == 0);
        r.checks
            .push(Check::new("C", Verdict::Fail, "9".into(), "1", "x"));
        r.finish();
        assert_eq!(r.exit_code(), 1);
        r.no_signal = true;
        r.finish();
        assert_eq!(r.exit_code(), 3);
        assert!(r.text().contains("RESULT: FAIL"));
        assert_eq!(file_part("UMC 1820 (USB)"), "UMC-1820--USB");
    }
}

//! 1.9.0 hw: CAPTURE your own gear as a NAM model. The training signal
//! plays through a hardware insert, its return is recorded and lined up
//! with the insert's PING, the levels are checked, and the pair goes to
//! `~/Music/NIRUDAW/captures/<name>/` (`input.wav`, `output.wav`, 48 kHz
//! mono 24-bit, the same length, and `capture.json` with the settings and
//! the latency), ready for the NAM trainer (`tools/nam-train.sh`).
//!
//! The signal:
//! * the NAM project's standard input (`input.wav`, version 3, 48 kHz),
//!   when it is on this machine: `$NIRUDAW_NAM_INPUT`, else
//!   `$XDG_DATA_HOME/nirudaw/nam/input.wav` (`tools/nam-input.sh`
//!   fetches it from the NAM project's link). Its licence is not stated,
//!   so NIRUDAW does not ship it.
//! * else NIRUDAW's own signal, made here at run time ([`own_signal`]):
//!   level steps of sines, sweeps and noise bursts (about 3 minutes).
//!   The trainer takes it as any custom input (its V3 checks are skipped;
//!   the pair is lined up already).
//!
//! In front of the signal the PING click train plays, and the capture's
//! own lag is found on it: it must agree with the insert's PING, or the
//! capture is refused (a dropout, the wrong input).
use crate::hwinsert::{analyze_ping, HwInsert, PingBuf};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The rate NAM trains at.
pub const RATE: u32 = 48_000;
/// Silence between the click train and the signal (seconds).
const GAP_SECS: f64 = 0.5;
/// The return must reach this peak (dBFS) to be worth training on.
pub const MIN_PEAK_DB: f32 = -30.0;
/// ... and stay under this one (no clipping at the input).
pub const MAX_PEAK: f32 = 0.98;

/// Where captures go.
pub fn captures_dir() -> PathBuf {
    crate::project::music_dir().join("captures")
}

/// Where the trained models go: NIRURACK's user folder.
pub fn rack_user_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".local/share")
        });
    base.join("nirux-audio/rack/user")
}

/// Where the standard NAM input is looked for.
pub fn nam_input_path() -> PathBuf {
    if let Some(p) = std::env::var_os("NIRUDAW_NAM_INPUT") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".local/share")
        });
    base.join("nirudaw/nam/input.wav")
}

/// The training signal and where it came from ("nam-v3" or "nirudaw").
pub fn signal() -> (Vec<f32>, &'static str) {
    let p = nam_input_path();
    if let Ok((ch, rate)) = niruaudio::audiofile::decode(&p) {
        if rate == RATE {
            if let Some(x) = ch.into_iter().next().filter(|x| x.len() > RATE as usize) {
                return (x, "nam-v3");
            }
        }
    }
    (own_signal(RATE, 180.0), "nirudaw")
}

/// NIRUDAW's own capture signal at `rate`, `secs` long: a cycle of level
/// steps (-36 to -3 dBFS) of sines across the range, log sweeps and band
/// limited noise bursts, with short gaps; deterministic.
pub fn own_signal(rate: u32, secs: f64) -> Vec<f32> {
    let n = (secs * rate as f64) as usize;
    let r = rate as f64;
    let mut out = vec![0.0f32; n];
    let mut seed = 0x1234_5678u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    };
    let seg = (2.0 * r) as usize;
    let levels = [-36.0f32, -24.0, -18.0, -12.0, -9.0, -6.0, -3.0];
    let mut lp = 0.0f32;
    let mut k = 0usize;
    let mut at = 0usize;
    while at < n {
        let end = (at + seg).min(n);
        let g = 10f32.powf(levels[k % levels.len()] / 20.0);
        let kind = (k / levels.len()) % 3;
        let f0 = 40.0 * 1.5f64.powi((k % 11) as i32);
        for (i, o) in out[at..end].iter_mut().enumerate() {
            let t = i as f64 / r;
            let len = (end - at) as f64 / r;
            // 10 ms fades and 50 ms of silence at the end of each step.
            let env = (t / 0.01).min(1.0).min(((len - 0.05 - t) / 0.01).max(0.0)) as f32;
            let v = match kind {
                0 => (std::f64::consts::TAU * f0.min(8000.0) * t).sin() as f32,
                1 => {
                    let (a, b) = (30.0f64, 16000.0f64);
                    let ph = std::f64::consts::TAU * a * len / (b / a).ln()
                        * ((b / a).powf(t / len) - 1.0);
                    ph.sin() as f32
                }
                _ => {
                    lp += 0.35 * (noise() - lp);
                    lp * 2.0
                }
            };
            *o = v * g * env;
        }
        at = end;
        k += 1;
    }
    out
}

/// What `capture.json` says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub name: String,
    /// "nam-v3" (the NAM project's input) or "nirudaw" (made here).
    pub signal: String,
    pub rate: u32,
    pub frames: usize,
    /// The insert's PING and the lag the capture's own clicks gave.
    pub ping_frames: u32,
    pub measured_frames: u32,
    /// The pair is lined up: `output.wav` frame k answers `input.wav`
    /// frame k (train with delay 0).
    pub aligned: bool,
    pub input_peak_db: f32,
    pub output_peak_db: f32,
    pub output_rms_db: f32,
    pub insert: HwInsert,
    pub device: String,
    pub track: String,
    /// When it was made (seconds since 1970).
    pub made: u64,
}

/// A capture being recorded: the buffer the insert plays (clicks, gap,
/// signal) and what is needed after.
pub struct Run {
    pub slot: u32,
    pub name: String,
    pub signal_src: &'static str,
    pub sig_len: usize,
    /// Where the signal starts in the train.
    pub head: usize,
    pub ping: u32,
    pub total: usize,
    pub started: std::time::Instant,
}

/// The buffer CAPTURE plays through the insert: the PING clicks, a gap,
/// `sig`; it records `max_lag` more.
pub fn capture_buf(sig: &[f32], rate: u32) -> (PingBuf, usize) {
    let mut b = PingBuf::new(rate);
    let head = b.train.len() + (GAP_SECS * rate as f64) as usize;
    b.train.resize(head, 0.0);
    b.train.extend_from_slice(sig);
    b.got = vec![0.0; b.train.len() + b.max_lag + crate::devices::CLICK_LEN];
    (b, head)
}

/// What a finished capture recorded: the return lined up with the
/// signal, and the lag its clicks gave.
pub fn align(b: &PingBuf, head: usize, sig_len: usize) -> Result<(Vec<f32>, u32), String> {
    let lag = analyze_ping(b).map_err(|e| format!("the clicks before the signal: {}", e.why()))?;
    let from = head + lag as usize;
    let out = b
        .got
        .get(from..from + sig_len)
        .ok_or("the recording is too short")?
        .to_vec();
    Ok((out, lag))
}

/// The level checks (Err: why the capture is not worth training on).
pub fn check_levels(out: &[f32]) -> Result<(f32, f32), String> {
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let rms = (out.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / out.len().max(1) as f64)
        .sqrt() as f32;
    let db = |v: f32| 20.0 * v.max(1e-9).log10();
    if peak >= MAX_PEAK {
        return Err(format!(
            "the return clips ({:.1} dBFS): lower SEND or the unit's output",
            db(peak)
        ));
    }
    if db(peak) < MIN_PEAK_DB {
        return Err(format!(
            "the return is too quiet ({:.1} dBFS peak): raise the unit's output or the input gain",
            db(peak)
        ));
    }
    Ok((db(peak), db(rms)))
}

/// A mono 24-bit PCM WAV.
pub fn write_wav24(path: &Path, rate: u32, x: &[f32]) -> Result<(), String> {
    let mut b = Vec::with_capacity(44 + x.len() * 3);
    let data = (x.len() * 3) as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 3).to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for v in x {
        let i = (v.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32;
        b.extend_from_slice(&i.to_le_bytes()[..3]);
    }
    std::fs::write(path, b).map_err(|e| format!("{}: {e}", path.display()))
}

/// A folder name for capture `name`.
pub fn folder(name: &str) -> PathBuf {
    let n = crate::export::safe_name(name.trim());
    captures_dir().join(if n.is_empty() { "capture".into() } else { n })
}

/// Write the pair and the JSON into `dir` (made). The files written.
pub fn write(
    dir: &Path,
    input: &[f32],
    output: &[f32],
    meta: &Meta,
) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let (i, o, j) = (
        dir.join("input.wav"),
        dir.join("output.wav"),
        dir.join("capture.json"),
    );
    write_wav24(&i, meta.rate, input)?;
    write_wav24(&o, meta.rate, output)?;
    let text = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    std::fs::write(&j, text + "\n").map_err(|e| format!("{}: {e}", j.display()))?;
    Ok(vec![i, o, j])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_signal_is_steady_and_in_range() {
        let x = own_signal(RATE, 30.0);
        assert_eq!(x.len(), 30 * RATE as usize);
        let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.5 && peak < 1.0, "{peak}");
        assert_eq!(x, own_signal(RATE, 30.0));
    }

    #[test]
    fn a_capture_is_lined_up_by_its_clicks_and_written_as_a_pair() {
        let sig = own_signal(RATE, 16.0);
        let (mut b, head) = capture_buf(&sig, RATE);
        // A software cable: 137 frames late, 6 dB down, a little noise.
        let lag = 137;
        let mut seed = 3u32;
        for k in 0..b.got.len() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 1e-4;
            let src = if k >= lag {
                b.train.get(k - lag).copied().unwrap_or(0.0)
            } else {
                0.0
            };
            b.got[k] = 0.5 * src + n;
        }
        let (out, got_lag) = align(&b, head, sig.len()).unwrap();
        assert_eq!(got_lag, lag as u32);
        assert_eq!(out.len(), sig.len());
        // Sample aligned: the return is the signal at half level.
        let err = sig
            .iter()
            .zip(&out)
            .map(|(a, b)| (0.5 * a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-3, "{err}");
        let (pk, _) = check_levels(&out).unwrap();
        assert!(pk < 0.0);
        let d = std::env::temp_dir().join(format!("nirudaw-capture-{}", std::process::id()));
        let meta = Meta {
            name: "TEST".into(),
            signal: "nirudaw".into(),
            rate: RATE,
            frames: sig.len(),
            ping_frames: lag as u32,
            measured_frames: got_lag,
            aligned: true,
            input_peak_db: 0.0,
            output_peak_db: pk,
            output_rms_db: -20.0,
            insert: HwInsert::default(),
            device: "test".into(),
            track: "GTR".into(),
            made: 0,
        };
        let files = write(&d, &sig, &out, &meta).unwrap();
        assert_eq!(files.len(), 3);
        let (ci, ri) = niruaudio::audiofile::decode(&files[0]).unwrap();
        let (co, ro) = niruaudio::audiofile::decode(&files[1]).unwrap();
        assert_eq!((ri, ro), (RATE, RATE));
        assert_eq!(ci[0].len(), co[0].len());
        assert!((ci[0][1000] - sig[1000]).abs() < 1e-5);
        let back: Meta =
            serde_json::from_str(&std::fs::read_to_string(&files[2]).unwrap()).unwrap();
        assert_eq!(back, meta);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn clipping_or_silence_is_refused() {
        assert!(check_levels(&[0.0; 1000]).is_err());
        assert!(check_levels(&[0.999; 1000]).is_err());
        assert!(check_levels(&[0.3; 1000]).is_ok());
    }
}

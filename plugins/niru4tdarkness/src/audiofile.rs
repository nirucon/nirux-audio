//! Reading a user's sample for the Tape Loop source (on the loader
//! thread). WAV through the kit; more formats once the kit's decoders are
//! shared.
use crate::loader::Audio;

/// The longest file a track loads (seconds at its own rate).
pub const MAX_SECONDS: f32 = 600.0;

pub fn load(path: &str) -> Result<Audio, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let w = niruaudio::wav::parse(&bytes).map_err(|e| format!("{path}: {e}"))?;
    let rate = w.sample_rate as f32;
    let max = (MAX_SECONDS * rate) as usize;
    let l: Vec<f32> = w.channels[0].iter().take(max).copied().collect();
    let r: Vec<f32> = w
        .channels
        .get(1)
        .unwrap_or(&w.channels[0])
        .iter()
        .take(max)
        .copied()
        .collect();
    let name = std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Audio {
        l,
        r,
        rate,
        loop_beats: 0.0,
        start_beat: 0.0,
        name,
    })
}

//! Reading a user's sample for the Tape Loop source (on the loader
//! thread): WAV, AIFF, FLAC, Ogg Vorbis and MP3 through the kit's decoders.
use crate::loader::Audio;
use niruaudio::engines::sampler;

pub fn load(path: &str) -> Result<Audio, String> {
    let data = sampler::load(path)?;
    let name = std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Audio {
        data,
        loop_beats: 0.0,
        start_beat: 0.0,
        name,
    })
}

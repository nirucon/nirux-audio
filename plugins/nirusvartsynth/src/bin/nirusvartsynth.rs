//! NIRUSVARTSYNTH as a standalone instrument: the same engine and pages
//! as the plugin, played from MIDI (or the computer keys Z to M) through
//! JACK (PipeWire) or ALSA, with a SETUP page, PLAY (the bed holds the
//! root, no MIDI needed), full screen, recording to WAV and the last
//! session restored. The host is the shared `niruapp`.
//!
//! RECORD writes the output as 32-bit float WAV to ~/Music/NIRUSVARTSYNTH.
//! The session is saved to ~/.config/nirux-audio/nirusvartsynth/session.txt.
use niruapp::AppSpec;

const USAGE: &str = "usage: nirusvartsynth [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
                      [--buffer FRAMES] [--midi all|none|\"Client: Port\"]
                      [--record FILE.wav] [--list-devices] [--list-midi] [--version]

Plays NIRUSVARTSYNTH from MIDI keyboards: keys below the split play the
bed (VEIL), keys above it the melody (WRAITH). In the window, PLAY holds
the bed on the root, and Z S X D C V G B H N J M , play C to C (Shift: an
octave up, the arrow keys move the octave).";

fn main() {
    niruapp::run::<nirusvartsynth::NiruSvartSynth>(AppSpec {
        name: "NIRUSVARTSYNTH",
        slug: "nirusvartsynth",
        music_dir: "NIRUSVARTSYNTH",
        usage: USAGE,
        no_midi_env: "NIRUSVARTSYNTH_NO_MIDI",
    });
}

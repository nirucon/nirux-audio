//! NIRUDRONE as a standalone instrument: the same engine and pages as the
//! plugin, played from MIDI (or the computer keys Z to M) through JACK
//! (PipeWire) or ALSA, with a SETUP page, PLAY (a whole Arc from the key's
//! root, no MIDI needed), full screen, recording to WAV and the last
//! session restored. The host is the shared `niruapp`.
//!
//! RECORD writes the output as 32-bit float WAV to ~/Music/NIRUDRONE. The
//! session is saved to ~/.config/nirux-audio/nirudrone/session.txt.
use niruapp::AppSpec;

const USAGE: &str = "usage: nirudrone [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
                 [--buffer FRAMES] [--midi all|none|\"Client: Port\"]
                 [--record FILE.wav] [--list-devices] [--list-midi] [--version]

Plays NIRUDRONE from MIDI keyboards: hold a key or a chord. In the window,
PLAY plays a whole piece from the key's root, and Z S X D C V G B H N J M ,
play C to C (Shift: an octave up, the arrow keys move the octave).";

fn main() {
    niruapp::run::<nirudrone::NiruDrone>(AppSpec {
        name: "NIRUDRONE",
        slug: "nirudrone",
        music_dir: "NIRUDRONE",
        usage: USAGE,
        no_midi_env: "NIRUDRONE_NO_MIDI",
    });
}

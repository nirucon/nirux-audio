//! NIRUPULSE as a standalone instrument: the same engine, kits and pages
//! as the plugin, played from MIDI (or the computer keys A to K) through
//! JACK (PipeWire) or ALSA, with a SETUP page, MIDI clock in, its own
//! clock for the repeats, full screen, recording to WAV and the last
//! session restored. The host is the shared `niruapp`.
//!
//! RECORD writes the master as 32-bit float WAV to ~/Music/NIRUPULSE. The
//! session is saved to ~/.config/nirux-audio/nirupulse/session.txt.
use niruapp::AppSpec;

const USAGE: &str = "usage: nirupulse [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
                 [--buffer FRAMES] [--midi all|none|\"Client: Port\"]
                 [--record FILE.wav] [--list-devices] [--list-midi] [--version]

Plays NIRUPULSE from MIDI keyboards and pads: keys 36 to 43 (C1 to G1,
middle C 60 being C3) play pads 1 to 8 unless the kit says otherwise. In
the window, A S D F G H J K play the pads too (Shift: harder).";

fn main() {
    niruapp::run::<nirupulse::NiruPulse>(AppSpec {
        name: "NIRUPULSE",
        slug: "nirupulse",
        music_dir: "NIRUPULSE",
        usage: USAGE,
        no_midi_env: "NIRUPULSE_NO_MIDI",
    });
}

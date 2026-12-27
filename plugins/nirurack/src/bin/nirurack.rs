//! NIRURACK as a standalone app: the audio input (both channels) through
//! the same rack, units and presets as the plugin, out through JACK
//! (PipeWire) or ALSA, recording the output to WAV and the last session
//! restored. The host is the shared `niruapp`.
//!
//!   nirurack [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
//!            [--input ID] [--input-mode left|right|mono|stereo]
//!            [--buffer FRAMES] [--record FILE.wav] [--list-devices]
//!            [--list-inputs] [--version]
use niruapp::AppSpec;

const USAGE: &str = "usage: nirurack [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
                [--input ID] [--input-mode left|right|mono|stereo]
                [--buffer FRAMES] [--record FILE.wav] [--list-devices]
                [--list-inputs] [--version]

Plays the audio input (both channels by default) through NIRURACK's four
outboard slots. --list-inputs shows the capture devices for --input. In the
window the gear menu chooses the input, its channels and the output; the
choice is kept in ~/.config/nirux-audio/nirurack/app.conf.";

fn main() {
    niruapp::run::<nirurack::NiruRack>(AppSpec {
        name: "NIRURACK",
        slug: "nirurack",
        music_dir: "NIRURACK",
        usage: USAGE,
        no_midi_env: "NIRURACK_NO_MIDI",
    });
}

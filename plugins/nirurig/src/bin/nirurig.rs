//! NIRURIG as a standalone app: the guitar on the audio input played
//! through the same rig, presets, packs and pages as the plugin, out
//! through JACK (PipeWire) or ALSA, with the tuner, recording the output
//! to WAV and the last session restored. The host is the shared `niruapp`.
//!
//!   nirurig [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
//!           [--input ID] [--input-mode left|right|mono|stereo]
//!           [--buffer FRAMES] [--record FILE.wav] [--list-devices]
//!           [--list-inputs] [--version]
//!
//! The input is the first physical capture ports (JACK) or "default"
//! (ALSA) unless `--input` or `input =` in
//! ~/.config/nirux-audio/nirurig/app.conf names one; the rig hears the
//! left (first) input on both sides unless `--input-mode` or
//! `input_mode =` says otherwise; the window's gear menu chooses both (and
//! the output) too. A small buffer (64 or 128 frames) keeps
//! the delay between string and speaker short. RECORD writes the output
//! as 32-bit float WAV to ~/Music/NIRURIG; the session is saved to
//! ~/.config/nirux-audio/nirurig/session.txt.
use niruapp::AppSpec;

const USAGE: &str = "usage: nirurig [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
               [--input ID] [--input-mode left|right|mono|stereo]
               [--buffer FRAMES] [--record FILE.wav] [--list-devices]
               [--list-inputs] [--version]

Plays the guitar on the audio input (input 1 by default) through NIRURIG.
--list-inputs shows the capture devices for --input. In the window the gear
menu chooses the input, its channels and the output; the choice is kept in
~/.config/nirux-audio/nirurig/app.conf.";

fn main() {
    niruapp::run::<nirurig::NiruRig>(AppSpec {
        name: "NIRURIG",
        slug: "nirurig",
        music_dir: "NIRURIG",
        usage: USAGE,
        no_midi_env: "NIRURIG_NO_MIDI",
    });
}

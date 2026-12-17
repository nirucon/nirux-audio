//! NIRU 4T DARKNESS as a standalone instrument: the same engine, presets
//! and pages as the plugin, played from MIDI keyboards through JACK
//! (PipeWire) or ALSA, with a LIVE page, MIDI clock in, its own clock
//! with PLAY and STOP, panic, full screen, recording the master to WAV and
//! the last session restored. The host is the shared `niruapp` (moved out
//! of this file in 0.28).
//!
//!   niru4tdarkness [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
//!                  [--buffer FRAMES] [--midi all|none|"Client: Port"]
//!                  [--record FILE.wav] [--list-devices] [--list-midi]
//!
//! RECORD writes the master as 32-bit float WAV to ~/Music/NIRU4TDARKNESS.
//! The session (the whole state, bounces included) is saved every few
//! seconds and on exit to ~/.config/nirux-audio/niru4tdarkness/session.txt
//! and comes back at the next start; a first start loads the factory Init.
//!
//! One runs per user: a second start asks the first one's window to come
//! up and exits with 3. Without a window (no X display) it says so on
//! stderr and as a desktop notification and exits with 4; `--no-gui`
//! plays without a window on purpose.
use niruapp::AppSpec;

const USAGE: &str = "usage: niru4tdarkness [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
                      [--buffer FRAMES] [--midi all|none|\"Client: Port\"]
                      [--record FILE.wav] [--list-devices] [--list-midi] [--version]

Plays NIRU 4T DARKNESS from MIDI keyboards. On the LIVE page: 1-8 recall a
snapshot, [ and ] step the preset, Space plays or stops, R records to
~/Music/NIRU4TDARKNESS, P is panic, F full screen; L opens LIVE.";

fn main() {
    niruapp::run::<niru4tdarkness::Niru4T>(AppSpec {
        name: "NIRU 4T DARKNESS",
        slug: "niru4tdarkness",
        music_dir: "NIRU4TDARKNESS",
        usage: USAGE,
        no_midi_env: "NIRU4T_NO_MIDI",
    });
}

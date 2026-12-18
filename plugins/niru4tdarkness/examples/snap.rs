//! Pictures of the editor for checking the layout:
//!   cargo run -p niru4tdarkness --example snap -- THEME OUT.png [SCALE] [MENU]
//! NIRUAUDIO_SNAP_PAGE=N picks the page; NIRU4T_SNAP_APP=1 draws the
//! standalone app's editor with its LIVE (8) and SETUP (9) pages, with a
//! made-up app state (devices, MIDI inputs, a recording).
use niru4tdarkness::ui_app::{AppAction, AppHooks, AppState, APP};

struct Demo;

impl AppHooks for Demo {
    fn state(&self) -> AppState {
        AppState {
            audio: "JACK  48000 HZ  256 FRAMES  (5.3 MS)".into(),
            devices: vec![
                "DEFAULT (JACK OR PIPEWIRE, ELSE ALSA)".into(),
                "JACK  system".into(),
                "ALSA  USB Audio Interface, USB Audio".into(),
                "ALSA  Built-in Audio Analog Stereo".into(),
            ],
            device: 1,
            devices_hidden: 3,
            buffers: vec![64, 128, 256, 512, 1024, 2048],
            buffer: 2,
            midi_inputs: vec![
                "AUTO (HARDWARE)".into(),
                "ALL INPUTS".into(),
                "NO MIDI".into(),
                "MPK mini 3: MPK mini 3 MIDI 1".into(),
                "USB Keys: USB Keys MIDI 1".into(),
                "Foot Controller: Port 1".into(),
            ],
            midi_input: 0,
            midi_present: vec![true, true, true, true, true, false],
            midi_channel: 0,
            clock_in: true,
            clock_bpm: 72.0,
            clock_running: false,
            playing: true,
            recording: true,
            record_info: "REC 03:12  niru4tdarkness-2026-12-16-213005.wav".into(),
            record_dir: "~/Music/NIRU4TDARKNESS".into(),
            sync: true,
            sync_line: "FOLLOW 96 BPM · BAR 12.3".into(),
            clock_out: "LEADER".into(),
            ..Default::default()
        }
    }
    fn act(&self, _a: AppAction) {}
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("niru4tdarkness.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    if std::env::var("NIRU4T_SNAP_APP").as_deref() == Ok("1") {
        niru4tdarkness::STANDALONE.store(true, std::sync::atomic::Ordering::Release);
        let _ = APP.set(Box::new(Demo));
    }
    niruaudio::devtools::snap::<niru4tdarkness::Niru4T>(
        theme,
        std::path::Path::new(out),
        scale,
        a.get(3).map(String::as_str),
    );
}

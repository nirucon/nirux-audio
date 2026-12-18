//! Pictures of the editor for checking the layout:
//!   cargo run -p nirupulse --example snap -- THEME OUT.png [SCALE] [MENU]
//! NIRUAUDIO_SNAP_PAGE=N picks the page (0 KIT, 1 PAD, 2 FX, 3 SETUP);
//! NIRUPULSE_SNAP_APP=1 draws the app's editor with a made-up app state;
//! NIRUPULSE_SNAP_PICKER=1 opens the source picker.
use niruapp::{AppAction, AppHooks, AppState, APP};

struct Demo;

impl AppHooks for Demo {
    fn state(&self) -> AppState {
        AppState {
            audio: "JACK  48000 HZ  256 FRAMES  (5.3 MS)".into(),
            devices: vec![
                "DEFAULT (JACK OR PIPEWIRE, ELSE ALSA)".into(),
                "JACK  system".into(),
                "ALSA  USB Audio Interface, USB Audio".into(),
            ],
            device: 1,
            buffers: vec![64, 128, 256, 512, 1024, 2048],
            buffer: 2,
            midi_inputs: vec![
                "AUTO (HARDWARE)".into(),
                "ALL INPUTS".into(),
                "NO MIDI".into(),
                "USB Pads: USB Pads MIDI 1".into(),
            ],
            midi_input: 0,
            midi_present: vec![true, true, true, true],
            clock_in: false,
            playing: true,
            record_dir: "~/Music/NIRUPULSE".into(),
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
    let out = a.get(1).map(String::as_str).unwrap_or("nirupulse.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    if std::env::var("NIRUPULSE_SNAP_APP").as_deref() == Ok("1") {
        nirupulse::STANDALONE.store(true, std::sync::atomic::Ordering::Release);
        let _ = APP.set(Box::new(Demo));
    }
    if std::env::var("NIRUPULSE_SNAP_PICKER").as_deref() == Ok("1") {
        nirupulse::ui::SNAP_PICKER.store(true, std::sync::atomic::Ordering::Release);
    }
    niruaudio::devtools::snap::<nirupulse::NiruPulse>(
        theme,
        std::path::Path::new(out),
        scale,
        a.get(3).map(String::as_str),
    );
}

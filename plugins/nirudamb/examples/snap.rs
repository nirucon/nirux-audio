//! Pictures of the editor for checking the layout:
//!   cargo run -p nirudamb --example snap -- THEME OUT.png [SCALE] [MENU]
//! NIRUAUDIO_SNAP_PAGE=N picks the page; NIRUDAMB_SNAP_APP=1 draws the
//! standalone app's editor (with its LIVE and SETUP pages) with an
//! example audio and MIDI setup (NIRUDAMB_SNAP_STEMS=1: stems on and
//! a stem take running).
use nirudamb::ui::{AppAction, AppHooks, AppState, APP};

struct Example;

fn row(key: &str, mask: u32, activity: u32, connected: bool) -> nirudamb::routing::RouteRow {
    nirudamb::routing::RouteRow {
        label: key.into(),
        key: key.into(),
        mask,
        activity,
        connected,
    }
}

impl AppHooks for Example {
    fn state(&self) -> AppState {
        // NIRUDAMB_SNAP_MIDI_OFF: as started with --midi none.
        let off = std::env::var("NIRUDAMB_SNAP_MIDI_OFF").is_ok();
        let row = |k: &str, m: u32, a: u32, c: bool| row(k, if off { 0 } else { m }, a, c);
        AppState {
            audio: "JACK (PIPEWIRE)  48000 HZ  256 FRAMES  (5.3 MS)".into(),
            devices: vec![
                "Default (JACK or PipeWire, else ALSA)".into(),
                "JACK  Built-in Audio Analog Stereo".into(),
                "JACK  UMC1820".into(),
                "ALSA  default".into(),
                "ALSA  HDA Intel PCH: ALC257 Analog (plughw:0,0)".into(),
            ],
            device: 0,
            devices_hidden: 3,
            advanced: false,
            buffers: vec![64, 128, 256, 512, 1024, 2048],
            buffer: 2,
            midi_routes: vec![
                row("Arturia KeyStep 37: KeyStep 37 MIDI 1", 0b1000011, 12, true),
                row("Roland FS: Foot Pedal", 0b1000000, 3, true),
                row("nanoKONTROL2: nanoKONTROL2 _ CTRL", 0b1111111, 0, true),
                row("Novation Launchkey 49: MIDI 1", 0b0001100, 0, false),
            ],
            midi_missing: false,
            midi_off: off,
            inputs: vec![
                "No input".into(),
                "system (2 inputs, JACK)".into(),
                "UMC1820 (8 inputs, JACK)".into(),
            ],
            input: 2,
            input_mode: 2,
            input_level: 0.12,
            input_alive: true,
            input_name: "JACK system:capture_1, system:capture_2".into(),
            midi_channel: "Omni".into(),
            recording: true,
            record_info: if std::env::var_os("NIRUDAMB_SNAP_STEMS").is_some() {
                "REC STEMS 12:41  9 FILES".into()
            } else {
                "REC 12:41  nirudamb-set-2026-12-11-213000.wav".into()
            },
            clock_in: false,
            meter: "4/4".into(),
            fullscreen: false,
            xruns: 0,
            status: String::new(),
            stems: std::env::var_os("NIRUDAMB_SNAP_STEMS").is_some(),
            stem_float: false,
            sync: true,
            sync_lan: false,
            sync_line: "LEAD 96 BPM · BAR 12.3".into(),
            sync_lead: true,
            clock_out: "LEADER".into(),
            clock_sending: true,
        }
    }
    fn act(&self, _a: AppAction) {}
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("nirudamb.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    if std::env::var("NIRUDAMB_SNAP_APP").as_deref() == Ok("1") {
        nirudamb::STANDALONE.store(true, std::sync::atomic::Ordering::Release);
        let _ = APP.set(Box::new(Example));
    }
    // NIRUDAMB_SNAP_PICKER=N: the sound list of channel N (0..5) open.
    if let Some(c) = std::env::var("NIRUDAMB_SNAP_PICKER")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
    {
        nirudamb::ui2::open_picker(c.min(5));
    }
    niruaudio::devtools::snap::<nirudamb::NiruDamb>(
        theme,
        std::path::Path::new(out),
        scale,
        a.get(3).map(String::as_str),
    );
}

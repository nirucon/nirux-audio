//! The hardware pass (Settings > Device > TEST > HARDWARE CHECKLIST):
//! what to try on each interface and controller NIRUDAW knows, ticked off
//! by hand and kept in `checklist.json` beside the UI settings. The same
//! lists are in docs/NIRUDAW.md ("Hardware checklist").

/// A device's checks: (key, name, matched by any of these words in the
/// sound device's or a MIDI port's name, the checks).
pub struct Kit {
    pub key: &'static str,
    pub name: &'static str,
    pub words: &'static [&'static str],
    pub midi: bool,
    pub checks: &'static [&'static str],
}

pub const KITS: &[Kit] = &[
    Kit {
        key: "umc1820",
        name: "Behringer UMC1820",
        words: &["umc1820", "umc18"],
        midi: false,
        checks: &[
            "Opens at 48 kHz, 256 frames, with all its inputs and outputs",
            "A tone on outputs 1-2 is heard on the monitors",
            "CUE 3-4: the click and the tone in the headphones only",
            "Each input's meter moves (1 to 8 are the combo jacks at the front)",
            "LATENCY MEASUREMENT with a cable out 3 to in 8: steady to the sample",
            "An 8-track recording of 10 minutes: no xruns, every file there",
            "USB out and back in: NIRUDAW says so in the status line",
        ],
    },
    Kit {
        key: "focusrite",
        name: "Focusrite Scarlett",
        words: &["scarlett", "focusrite"],
        midi: false,
        checks: &[
            "Opens at 48 kHz with its inputs and outputs",
            "A tone on outputs 1-2 is heard; the headphones follow 1-2",
            "Input 1 and 2 meters move (direct monitor off: no double sound)",
            "Air and the gain halo do not change what NIRUDAW records",
            "LATENCY MEASUREMENT with a cable: steady to the sample",
            "A 10 minute recording: no xruns",
        ],
    },
    Kit {
        key: "mbox",
        name: "Avid Mbox",
        words: &["mbox"],
        midi: false,
        checks: &[
            "Found and opened (class compliant on Linux, the 3rd gen and later)",
            "A tone on outputs 1-2 is heard",
            "Both input meters move; the mix knob does not reach the recording",
            "Its MIDI in plays the selected instrument",
            "A 10 minute recording: no xruns",
        ],
    },
    Kit {
        key: "laptop",
        name: "The laptop's own sound",
        words: &["hda", "pch", "generic", "alc", "sof", "acp", "internal"],
        midi: false,
        checks: &[
            "A tone left then right from the speakers",
            "Headphones in: the speakers go quiet, the tone is in the headphones",
            "The built-in microphone's meter moves",
            "Bluetooth headphones: NIRUDAW warns that recording will not line up",
            "Play the Night Drive demo for 10 minutes on battery: no xruns",
        ],
    },
    Kit {
        key: "mpk",
        name: "AKAI MPK mini 3",
        words: &["mpk mini", "mpkmini"],
        midi: true,
        checks: &[
            "Keys play the selected instrument; the octave buttons move them",
            "Pads (channel 10) play a NIRUSAMPLE or NIRUPULSE drum track",
            "Knobs K1-K8 (CC 70-77) move the instrument's first eight controls",
            "The joystick bends (left and right) and modulates (up)",
            "The sustain pedal holds notes",
            "Recording keeps every note and the bends",
        ],
    },
    Kit {
        key: "nanokontrol2",
        name: "KORG nanoKONTROL2",
        words: &["nanokontrol2"],
        midi: true,
        checks: &[
            "Faders 1-8 move tracks 1-8; the knobs pan them",
            "S, M and R buttons solo, mute and arm",
            "Play, stop, record, rewind and forward drive the transport",
            "TRACK selects tracks; track 9 selected: the faders are 9 to 16",
            "Cycle turns the loop on and off; the marker buttons set and step",
            "With NIRUNANOK2: the box is NIRUDAW's while it has the focus",
        ],
    },
    Kit {
        key: "fcb1010",
        name: "Behringer FCB1010",
        words: &["fcb"],
        midi: true,
        checks: &[
            "Its lamp on the TEST page blinks with every pedal (PC on channel 1)",
            "PC 0 records, again throws the take away and records again",
            "PC 2 keeps the take and records again; PC 1 stops and keeps",
            "PC 3 plays and stops; PC 4 undoes",
            "PC 10 and 11 select tracks, PC 12 arms the selected one",
            "The same pedals do the same in REAPER (reaper-suite's layout)",
        ],
    },
];

/// The kits that fit the sound device and the MIDI ports.
pub fn present(device: &str, ports: &[String]) -> Vec<&'static Kit> {
    let d = device.to_lowercase();
    KITS.iter()
        .filter(|k| {
            if k.midi {
                ports
                    .iter()
                    .any(|p| k.words.iter().any(|w| p.to_lowercase().contains(w)))
            } else {
                k.words.iter().any(|w| d.contains(w))
            }
        })
        .collect()
}

fn path() -> std::path::PathBuf {
    super::config::dir().join("checklist.json")
}

/// The ticked checks ("umc1820:3").
pub fn load() -> std::collections::BTreeSet<String> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(done: &std::collections::BTreeSet<String>) {
    let p = path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string_pretty(done) {
        let tmp = p.with_extension("json.part");
        if std::fs::write(&tmp, t).is_ok() {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_find_their_lists() {
        let k = present(
            "UMC1820 48 kHz 256",
            &["MPK mini 3 MIDI 1".into(), "nanoKONTROL2 _ CTRL".into()],
        );
        let keys: Vec<&str> = k.iter().map(|k| k.key).collect();
        assert_eq!(keys, ["umc1820", "mpk", "nanokontrol2"]);
        assert_eq!(present("HDA Intel PCH", &[])[0].key, "laptop");
        for k in KITS {
            assert!(!k.checks.is_empty());
            for c in k.checks {
                assert!(!c.contains('—') && !c.contains('–'), "{c}");
            }
        }
    }
}

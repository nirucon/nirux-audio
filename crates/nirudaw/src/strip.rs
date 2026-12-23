//! The CONSOLE's channel strip rules, shared by the engine and the UI:
//! which section a NIRUSTRIP control belongs to (touching a control of a
//! section that is out switches the section in), the channel presets and
//! the words a frozen channel shows.
use nirustrip::params as sp;

/// What a frozen channel says when it is touched.
pub const FROZEN: &str = "FROZEN: unfreeze to change";

/// The section switch (`eq_in` or `comp_in`) a control turns on when it
/// is touched while its section is out; None for controls that work on
/// their own (input, drive, filters, gate, output).
pub fn auto_in(key: &str) -> Option<&'static str> {
    match key {
        "threshold" | "ratio" | "attack" | "release" | "makeup" | "comp_mix" | "comp_type"
        | "sc_hpf" => Some("comp_in"),
        "low_gain" | "low_freq" | "lm_gain" | "lm_freq" | "lm_q" | "hm_gain" | "hm_freq"
        | "hm_q" | "high_gain" | "high_freq" | "atten" | "eq_mode" => Some("eq_in"),
        _ => None,
    }
}

/// The same by parameter index (the UI's).
pub fn auto_in_index(i: usize) -> Option<usize> {
    let key = sp::PARAMS.get(i)?.key;
    let sw = auto_in(key)?;
    sp::PARAMS.iter().position(|p| p.key == sw)
}

/// Parameters a copy, a paste or a preset never carries: the channel's
/// own analog parts.
pub fn keeps(key: &str) -> bool {
    matches!(key, "unit")
}

/// A channel preset: a name and its values over the strip's defaults
/// (the desk model stays as it is).
pub struct ChannelPreset {
    pub name: &'static str,
    pub values: &'static [(&'static str, f32)],
}

pub const PRESETS: &[ChannelPreset] = &[
    ChannelPreset {
        name: "VOCAL",
        values: &[
            ("drive", 35.0),
            ("hpf", 90.0),
            ("lm_gain", -2.0),
            ("lm_freq", 300.0),
            ("hm_gain", 2.0),
            ("hm_freq", 3000.0),
            ("high_gain", 3.0),
            ("high_freq", 10000.0),
            ("comp_in", 1.0),
            ("threshold", -20.0),
            ("ratio", 3.0),
            ("attack", 5.0),
            ("release", 120.0),
            ("makeup", 2.0),
        ],
    },
    ChannelPreset {
        name: "KICK",
        values: &[
            ("drive", 40.0),
            ("low_gain", 4.0),
            ("low_freq", 60.0),
            ("lm_gain", -4.0),
            ("lm_freq", 350.0),
            ("lm_q", 1.4),
            ("hm_gain", 3.0),
            ("hm_freq", 3500.0),
            ("comp_in", 1.0),
            ("threshold", -14.0),
            ("ratio", 4.0),
            ("attack", 20.0),
            ("release", 80.0),
            ("makeup", 1.0),
        ],
    },
    ChannelPreset {
        name: "SNARE",
        values: &[
            ("drive", 45.0),
            ("hpf", 80.0),
            ("lm_gain", 2.0),
            ("lm_freq", 200.0),
            ("hm_gain", 3.0),
            ("hm_freq", 4000.0),
            ("comp_in", 1.0),
            ("threshold", -16.0),
            ("ratio", 4.0),
            ("attack", 10.0),
            ("release", 100.0),
            ("makeup", 1.0),
        ],
    },
    ChannelPreset {
        name: "BASS",
        values: &[
            ("drive", 50.0),
            ("hpf", 35.0),
            ("low_gain", 3.0),
            ("low_freq", 80.0),
            ("lm_gain", -2.0),
            ("lm_freq", 250.0),
            ("hm_gain", 2.0),
            ("hm_freq", 1200.0),
            ("comp_in", 1.0),
            ("threshold", -20.0),
            ("ratio", 4.0),
            ("attack", 15.0),
            ("release", 150.0),
            ("makeup", 2.0),
        ],
    },
    ChannelPreset {
        name: "DRUM BUS",
        values: &[
            ("mode", 1.0),
            ("drive", 55.0),
            ("low_gain", 1.5),
            ("high_gain", 2.0),
            ("comp_in", 1.0),
            ("threshold", -12.0),
            ("ratio", 2.0),
            ("attack", 30.0),
            ("release", 100.0),
            ("makeup", 2.0),
            ("comp_mix", 70.0),
        ],
    },
    ChannelPreset {
        name: "PAD",
        values: &[
            ("drive", 25.0),
            ("hpf", 120.0),
            ("lm_gain", -3.0),
            ("lm_freq", 400.0),
            ("high_gain", 2.0),
            ("high_freq", 12000.0),
            ("comp_in", 1.0),
            ("threshold", -24.0),
            ("ratio", 2.0),
            ("attack", 50.0),
            ("release", 400.0),
        ],
    },
    ChannelPreset {
        name: "GUITAR",
        values: &[
            ("drive", 40.0),
            ("hpf", 100.0),
            ("lpf", 12000.0),
            ("lm_gain", -2.0),
            ("lm_freq", 400.0),
            ("hm_gain", 2.0),
            ("hm_freq", 2500.0),
            ("comp_in", 1.0),
            ("threshold", -18.0),
            ("ratio", 2.5),
            ("attack", 20.0),
            ("release", 150.0),
        ],
    },
    ChannelPreset {
        name: "WARM",
        values: &[("drive", 65.0), ("low_gain", 1.5), ("high_gain", -1.5)],
    },
];

/// Every value of a preset (or the plain defaults for None) for a strip
/// in desk model `model`: (key, value) for all but the kept ones.
pub fn preset_values(p: Option<&ChannelPreset>, model: f32) -> Vec<(String, f32)> {
    sp::PARAMS
        .iter()
        .filter(|q| !keeps(q.key))
        .map(|q| {
            let v = if q.key == "model" {
                model
            } else {
                p.and_then(|p| p.values.iter().find(|(k, _)| *k == q.key))
                    .map(|(_, v)| *v)
                    .unwrap_or(q.default)
            };
            (q.key.to_string(), q.sanitize(v))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_control_switches_its_own_section() {
        assert_eq!(auto_in("threshold"), Some("comp_in"));
        assert_eq!(auto_in("ratio"), Some("comp_in"));
        assert_eq!(auto_in("hm_gain"), Some("eq_in"));
        assert_eq!(auto_in("drive"), None);
        assert_eq!(auto_in("gate"), None);
        assert_eq!(auto_in("hpf"), None);
        // Every key named is a real parameter.
        for p in sp::PARAMS.iter() {
            if let Some(sw) = auto_in(p.key) {
                assert!(sp::PARAMS.iter().any(|q| q.key == sw));
            }
        }
        assert_eq!(auto_in_index(sp::THRESHOLD), Some(sp::COMP_IN));
        assert_eq!(auto_in_index(sp::LOW_GAIN), Some(sp::EQ_IN));
        assert_eq!(auto_in_index(sp::DRIVE), None);
    }

    #[test]
    fn presets_name_real_parameters_in_range() {
        for p in PRESETS {
            for (k, v) in p.values {
                let q = sp::PARAMS
                    .iter()
                    .find(|q| q.key == *k)
                    .unwrap_or_else(|| panic!("{}: {k}", p.name));
                assert!(
                    (q.min.min(q.max)..=q.max.max(q.min)).contains(v),
                    "{} {k} {v}",
                    p.name
                );
            }
            let all = preset_values(Some(p), 2.0);
            assert_eq!(all.len(), sp::PARAMS.len() - 1);
            assert!(all.iter().any(|(k, v)| k == "model" && *v == 2.0));
        }
    }
}

//! NIRUBEAT kits for importing into PULSE.
//!
//! A NIRUBEAT kit is a preset file: its knobs in `[params]` and, since
//! NIRUBEAT 0.10, the user sample of each voice in a `[strings]` section
//! (`sample_kick = "~/Drums/Kick.wav"`). A saved project or state carries
//! the same slots as `string.sample_kick = ...` header lines. Patterns are
//! not part of a kit. PULSE takes the samples: each NIRUBEAT voice goes to
//! the PULSE voice closest in role (`PULSE_FOR`), or the next free one.
use super::pulse::PULSE_VOICES;
use crate::preset::unquote;

/// NIRUBEAT's twelve voices, in its order.
pub const NIRUBEAT_VOICES: [&str; 12] = [
    "Kick",
    "War Drum",
    "Snare",
    "Clap",
    "Tom Low",
    "Tom High",
    "Frame Drum",
    "Hat Closed",
    "Hat Open",
    "Metal",
    "Chain",
    "Gong",
];

/// NIRUBEAT's text slot keys of the voices' samples.
pub const NIRUBEAT_SAMPLE_KEYS: [&str; 12] = [
    "sample_kick",
    "sample_war",
    "sample_snare",
    "sample_clap",
    "sample_tom_low",
    "sample_tom_high",
    "sample_frame",
    "sample_hat_closed",
    "sample_hat_open",
    "sample_metal",
    "sample_chain",
    "sample_gong",
];

/// The PULSE voice each NIRUBEAT voice prefers (Kick to Heartbeat, War Drum
/// to Ritual Drum, Snare to Taiko, Clap to Bones, the toms to Taiko and
/// Frame Drum, the hats to Bones and Chains, Metal to Clank, Chain to
/// Chains, Gong to Thunder).
pub const PULSE_FOR: [usize; 12] = [5, 1, 2, 3, 2, 0, 0, 3, 4, 6, 4, 7];

/// The user samples of a NIRUBEAT kit, preset or state text: (NIRUBEAT
/// voice, path as written), in voice order. Empty paths are left out.
pub fn sample_paths(text: &str) -> Vec<(usize, String)> {
    let mut found: [Option<String>; 12] = Default::default();
    let mut in_strings = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_strings = line == "[strings]";
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let key = if in_strings {
            k
        } else if let Some(x) = k.strip_prefix("string.") {
            x
        } else {
            continue;
        };
        if let Some(i) = NIRUBEAT_SAMPLE_KEYS.iter().position(|s| *s == key) {
            let v = unquote(v);
            if !v.is_empty() {
                found[i] = Some(v);
            }
        }
    }
    found
        .into_iter()
        .enumerate()
        .filter_map(|(i, p)| p.map(|p| (i, p)))
        .collect()
}

/// A kit's samples placed on the PULSE voices: each on its preferred voice,
/// the others then on the free ones; what does not fit is left out.
pub fn to_pulse(text: &str) -> [Option<String>; PULSE_VOICES] {
    let mut out: [Option<String>; PULSE_VOICES] = Default::default();
    let mut rest = Vec::new();
    // First every sample on its preferred voice, then the rest where free.
    for (v, path) in sample_paths(text) {
        let want = PULSE_FOR[v];
        if out[want].is_none() {
            out[want] = Some(path);
        } else {
            rest.push(path);
        }
    }
    for path in rest {
        if let Some(k) = (0..PULSE_VOICES).find(|&k| out[k].is_none()) {
            out[k] = Some(path);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_kit_and_a_state() {
        let kit = "name = \"My Kit\"\n[strings]\nsample_kick = \"~/Drums/Kick.wav\"\nsample_gong = \"/x/gong \\\"big\\\".wav\"\nsample_snare = \"\"\n[params]\nkick_level = -3\n";
        assert_eq!(
            sample_paths(kit),
            vec![
                (0, "~/Drums/Kick.wav".to_string()),
                (11, "/x/gong \"big\".wav".to_string())
            ]
        );
        let state = "string.sample_war = \"/a/war.wav\"\nstring.sample_edit = \"/a/war.wav\"\n";
        assert_eq!(sample_paths(state), vec![(1, "/a/war.wav".to_string())]);
        let p = to_pulse(kit);
        assert_eq!(p[5].as_deref(), Some("~/Drums/Kick.wav"));
        assert_eq!(p[7].as_deref(), Some("/x/gong \"big\".wav"));
    }

    #[test]
    fn a_full_kit_fills_the_eight_voices() {
        let mut t = String::from("[strings]\n");
        for k in NIRUBEAT_SAMPLE_KEYS {
            t.push_str(&format!("{k} = \"/s/{k}.wav\"\n"));
        }
        let p = to_pulse(&t);
        assert!(p.iter().all(|x| x.is_some()));
        assert_eq!(p[6].as_deref(), Some("/s/sample_metal.wav"));
    }
}

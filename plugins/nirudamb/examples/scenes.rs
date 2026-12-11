//! Writes the scenes of the factory presets into their data line:
//!   cargo run -p nirudamb --example scenes -- presets/*.toml
//!
//! A preset's scenes are written by hand as changes from the patch:
//! `scene2 = "c1_level=-3 darkness=70 c4_mute=off"`. Scene 1 is the patch
//! itself. This tool turns them into the data words NIRUDAMB morphs
//! between (the `data` line) and checks every value.
//!
//! A scene may also set the 0.19 rows (`SCENE2_IDS`: Distance, Shimmer,
//! Freeze, Space, Breath, the FX slots, Stretch and PULSE's bus). Only the
//! rows a scene names are its own (its mask bits); every other scene,
//! scene 1 included, leaves them to the patch. A patch whose scenes name
//! none of them carries no such region (as before 0.20).
use niruaudio::preset;
use nirudamb::params::*;

fn main() {
    for path in std::env::args().skip(1) {
        let text = std::fs::read_to_string(&path).expect("read");
        let (header, base) = preset::parse(&PARAMS, &text);
        let mut words = vec![0u32; LEARN_BASE];
        let mut scene2 = vec![0u32; SCENE_COUNT * SCENE2_WORDS];
        let mut scene2_used = false;
        for s in 0..SCENE_COUNT {
            let mut v = base.clone();
            if s > 0 {
                let Some(spec) = header.get(&format!("scene{}", s + 1)) else {
                    continue;
                };
                for item in spec.split_whitespace() {
                    let (k, val) = item
                        .split_once('=')
                        .unwrap_or_else(|| panic!("{path}: scene{} item {item}", s + 1));
                    let i = PARAMS
                        .iter()
                        .position(|p| p.key == k)
                        .unwrap_or_else(|| panic!("{path}: no parameter {k}"));
                    assert!(
                        SCENE_IDS.contains(&i) || SCENE2_IDS.contains(&i),
                        "{path}: {k} is not stored in a scene"
                    );
                    v[i] = PARAMS[i]
                        .parse(&val.replace('_', " "))
                        .unwrap_or_else(|| panic!("{path}: {k} = {val}?"));
                    if let Some(k2) = SCENE2_IDS.iter().position(|x| *x == i) {
                        let b = s * SCENE2_WORDS;
                        scene2[b + k2 / 32] |= 1 << (k2 % 32);
                        scene2[b + SCENE2_MASK + k2] = v[i].to_bits();
                        scene2_used = true;
                    }
                }
            }
            let base_w = s * SCENE_WORDS;
            words[base_w] = 1;
            for (k, id) in SCENE_IDS.iter().enumerate() {
                words[base_w + 1 + k] = v[*id].to_bits();
            }
        }
        // PULSE (0.19): `pulse1` .. `pulse8`, `pulse_var`, `pulse_fill`
        // (patterns as text, see `pulse::pattern_words`) and
        // `pulse_scenes` (the pattern of each scene, "-" for none).
        let mut pulse_used = false;
        let mut pulse_words = vec![0u32; SCENE2_BASE - PULSE_MAP];
        for p in 0..PULSE_PATTERNS {
            let key = match p {
                PAT_VAR => "pulse_var".to_string(),
                PAT_FILL => "pulse_fill".to_string(),
                _ => format!("pulse{}", p + 1),
            };
            if let Some(t) = header.get(&key) {
                let w = nirudamb::pulse::pattern_words(t)
                    .unwrap_or_else(|e| panic!("{path}: {key}: {e}"));
                let b = nirudamb::pulse::pattern_base(p) - PULSE_MAP;
                pulse_words[b..b + PAT_WORDS].copy_from_slice(&w);
                pulse_used = true;
            }
        }
        if let Some(t) = header.get("pulse_scenes") {
            for (s, item) in t.split_whitespace().enumerate().take(SCENE_COUNT) {
                pulse_words[s] = match item {
                    "-" => nirudamb::pulse::MAP_NONE,
                    n => n
                        .parse::<u32>()
                        .ok()
                        .filter(|n| (1..=8).contains(n))
                        .unwrap_or_else(|| panic!("{path}: pulse_scenes {n}?")),
                };
            }
            pulse_used = true;
        }
        if pulse_used || scene2_used {
            words.resize(PULSE_MAP, 0);
            words.extend_from_slice(&pulse_words);
        }
        if scene2_used {
            words.extend_from_slice(&scene2);
            assert_eq!(words.len(), DATA_LEN);
        }
        let hex: String = words.iter().map(|w| format!("{w:08x}")).collect();
        let mut out = String::new();
        let mut done = false;
        for line in text.lines() {
            if line.starts_with("data = ") {
                continue;
            }
            out += line;
            out.push('\n');
            if !done && line.starts_with("category = ") {
                out += &format!("data = \"{hex}\"\n");
                done = true;
            }
        }
        assert!(done, "{path}: no category line");
        std::fs::write(&path, out).expect("write");
    }
}

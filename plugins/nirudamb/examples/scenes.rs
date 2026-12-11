//! Writes the scenes of the factory presets into their data line:
//!   cargo run -p nirudamb --example scenes -- presets/*.toml
//!
//! A preset's scenes are written by hand as changes from the patch:
//! `scene2 = "c1_level=-3 darkness=70 c4_mute=off"`. Scene 1 is the patch
//! itself. This tool turns them into the data words NIRUDAMB morphs
//! between (the `data` line) and checks every value.
use niruaudio::preset;
use nirudamb::params::*;

fn main() {
    for path in std::env::args().skip(1) {
        let text = std::fs::read_to_string(&path).expect("read");
        let (header, base) = preset::parse(&PARAMS, &text);
        let mut words = vec![0u32; LEARN_BASE];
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
                        SCENE_IDS.contains(&i),
                        "{path}: {k} is not stored in a scene"
                    );
                    v[i] = PARAMS[i]
                        .parse(&val.replace('_', " "))
                        .unwrap_or_else(|| panic!("{path}: {k} = {val}?"));
                }
            }
            let base_w = s * SCENE_WORDS;
            words[base_w] = 1;
            for (k, id) in SCENE_IDS.iter().enumerate() {
                words[base_w + 1 + k] = v[*id].to_bits();
            }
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

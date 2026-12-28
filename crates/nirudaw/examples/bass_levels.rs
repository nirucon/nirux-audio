//! The bass sounds' levels (development only): for each sound the Amp
//! Level that puts the riff at TARGET LUFS with its capture (the packs
//! installed here), and the stand-in's dB that puts LEVIATHAN at the
//! capture's loudness without them. Prints the numbers to write into
//! `bass_sounds.rs` (`amp_level = ...`, `stand_in = "Leviathan ..."`).
//!   bass_levels [TARGET]
use nirudaw::bass_sounds::{self, over, render_riff, BassSound};

fn lufs(s: &BassSound) -> (f32, f32) {
    let (l, r) = render_riff(s);
    let st = nirudaw::assist::measure::stats(&l, &r, 48000);
    (st.lufs, st.true_peak)
}

fn with(s: &BassSound, lines: &str) -> BassSound {
    let mut t = s.clone();
    t.rig = over("nirurig", &s.rig, lines).unwrap();
    t
}

fn main() {
    let target: f32 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(-20.0);
    let empty = std::env::temp_dir().join(format!("bass-levels-{}", std::process::id()));
    let real = nirurig::packs::packs_root();
    println!("| SOUND | AMP LEVEL | STAND IN | LUFS | dBTP | STAND-IN LUFS | dBTP |");
    for s in bass_sounds::all().iter() {
        nirurig::packs::set_packs_root(real.clone());
        let mut level = 0.0f32;
        let mut cap = (0.0, 0.0);
        for _ in 0..4 {
            let t = with(s, &format!("amp_level = {level}"));
            cap = lufs(&t);
            let d = target - cap.0;
            if d.abs() < 0.15 {
                break;
            }
            level = (level + d).clamp(-18.0, 18.0);
        }
        let mut trim = 0.0f32;
        let mut si = (f32::NAN, f32::NAN);
        if !s.captures.is_empty() {
            nirurig::packs::set_packs_root(Some(empty.clone()));
            for _ in 0..4 {
                let t = with(
                    s,
                    &format!("amp_level = {level}\n[strings]\nstand_in = \"Leviathan {trim:.1}\""),
                );
                si = lufs(&t);
                let d = cap.0 - si.0;
                if d.abs() < 0.15 {
                    break;
                }
                trim = (trim + d).clamp(-24.0, 24.0);
            }
        }
        println!(
            "| {} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} |",
            s.name, level, trim, cap.0, cap.1, si.0, si.1
        );
    }
}

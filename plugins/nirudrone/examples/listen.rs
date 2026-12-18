//! A listening pack: one short render per world and whole Arc pieces, as
//! 16-bit WAV files:
//!   cargo run --release -p nirudrone --example listen -- OUT_DIR [PIECE..]
//! Each world plays its presets' chord (F2 C3 F3, or the preset's own key
//! for a set key) for 50 s with 10 s of tail, the Arc off. Each PIECE (a
//! preset name with an Arc) is played whole: the chord held for the Arc's
//! length, then 20 s of tail. Without PIECE: Ashen Procession and Eye of
//! the Storm.
#[path = "common/audition.rs"]
mod audition;

use niruaudio::plugin::NoteKind;
use niruaudio::preset::parse_preset;
use nirudrone::params::*;
use std::path::Path;

/// One preset per world, the first one 2.0 added (the world's own sound).
const WORLDS: &[&str] = &[
    "First Light Below",
    "Ashes on Black Water",
    "Hollow Orbit",
    "Requiem Vault",
    "Smoke Over Altars",
    "Ninth Night",
    "Ice Shelf Groan",
    "Wire and Grit",
    "Widow Strings",
    "Trench Pressure",
    "Black Rain",
    "Rotten Reels",
];

fn stem(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}

fn find(name: &str) -> (String, Vec<f32>) {
    nirudrone::FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true))
        .find(|p| p.name == name)
        .map(|p| (p.category, p.values))
        .unwrap_or_else(|| panic!("no preset {name}"))
}

fn held(keys: &[u8], until: f32) -> Vec<(f32, NoteKind)> {
    let mut ev = audition::chord_on(keys);
    for &key in keys {
        ev.push((until, NoteKind::Off { key, velocity: 0.0 }));
    }
    ev
}

fn write(dir: &Path, file: &str, l: &[f32], r: &[f32]) {
    std::fs::write(dir.join(file), audition::wav(l, r)).expect("write");
    println!(
        "{file:48} {:6.1} LUFS  peak {:6.1} dBFS  {:5.1} min",
        audition::lufs(l, r),
        20.0 * audition::peak(l, r).max(1e-9).log10(),
        l.len() as f32 / audition::SR / 60.0
    );
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = Path::new(a.first().map(String::as_str).unwrap_or("listening-pack")).to_path_buf();
    std::fs::create_dir_all(&dir).expect("out dir");
    let pieces: Vec<String> = if a.len() > 1 {
        a[1..].to_vec()
    } else {
        vec!["Ashen Procession".into(), "Eye of the Storm".into()]
    };
    std::thread::scope(|sc| {
        for (k, name) in WORLDS.iter().enumerate() {
            let dir = dir.clone();
            sc.spawn(move || {
                let (cat, mut v) = find(name);
                v[ARC] = 0.0;
                let (l, r) = audition::render(&v, &held(&audition::CHORD, 50.0), 60.0);
                write(
                    &dir,
                    &format!("{:02}-{}-{}.wav", k + 1, stem(&cat), stem(name)),
                    &l,
                    &r,
                );
            });
        }
        for (k, name) in pieces.iter().enumerate() {
            let dir = dir.clone();
            sc.spawn(move || {
                let (_, v) = find(name);
                let form = v[ARC].round() as usize;
                assert!(form > 0, "{name} has no Arc");
                let len = 60.0 * ARC_MINUTES_VAL[v[ARC_LEN].round() as usize];
                let (l, r) = audition::render(&v, &held(&[38, 45, 50], len), len + 20.0);
                write(
                    &dir,
                    &format!("piece-{}-{}-{}.wav", k + 1, stem(name), stem(ARCS[form])),
                    &l,
                    &r,
                );
            });
        }
    });
}

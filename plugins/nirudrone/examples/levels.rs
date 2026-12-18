//! Prints each factory preset's loudness with the level phrase, and each
//! layer alone at full level next to the overtones (for the layer gains):
//!   cargo run --release -p nirudrone --example levels [layers]
#[path = "common/audition.rs"]
mod audition;
use niruaudio::engines::drone::params::*;
use niruaudio::preset::parse_preset;

fn main() {
    let layers = std::env::args().any(|a| a == "layers");
    if layers {
        let base: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
        for (name, idx) in [
            ("harmonic", HARMONIC),
            ("sub", SUB),
            ("air", AIR),
            ("metal", METAL),
            ("grain", GRAIN),
            ("choir", CHOIR),
            ("abyss", ABYSS),
            ("strings", STRINGS),
            ("weather", WEATHER),
        ] {
            let mut v = base.clone();
            for k in [HARMONIC, SUB, AIR, METAL] {
                v[k] = 0.0;
            }
            v[idx] = 100.0;
            v[SPACE] = 0.0;
            v[DRIVE] = 0.0;
            v[CUTOFF] = 18000.0;
            v[ATTACK] = 10.0;
            let (l, r) = audition::level_render(&v);
            println!(
                "{name:10} {:6.1} LUFS  peak {:6.1} dBFS",
                audition::lufs(&l, &r),
                20.0 * audition::peak(&l, &r).max(1e-9).log10()
            );
        }
        return;
    }
    let all: Vec<(String, String, f32, f32, f32, f32)> = std::thread::scope(|sc| {
        let hs: Vec<_> = nirudrone::FACTORY
            .iter()
            .map(|t| {
                sc.spawn(move || {
                    let p = parse_preset(&PARAMS, t, true);
                    let (l, r) = audition::level_render(&p.values);
                    let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
                    let (hi, lo) = audition::bands(&mono, 60.0, 4000.0);
                    (
                        p.name,
                        p.category,
                        audition::lufs(&l, &r),
                        audition::peak(&l, &r),
                        lo,
                        hi,
                    )
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (name, cat, lufs, pk, lo, hi) in all {
        println!(
            "{name:26} {cat:13} {lufs:6.1} LUFS  peak {:6.1} dBFS  <60 Hz {:4.1} %  >4 kHz {:4.1} %",
            20.0 * pk.max(1e-9).log10(),
            lo * 100.0,
            hi * 100.0
        );
    }
}

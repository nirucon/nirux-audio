//! Derive NIRUBASS's short transients from the CC0 DI recordings
//! (development only; the recordings are never in git):
//!   cargo run --release -p nirubass --example extract -- SAMPLES_DIR OUT_DIR
//! SAMPLES_DIR holds karoryfer.black-and-blue-basses, karoryfer.growlybass,
//! karoryfer.swagbass and yamaha-rbx (FreePats), each with its CC0 licence
//! file, which this checks first. Writes one 16-bit 48 kHz mono file per
//! transient (`*.raw`, little endian), high-passed and windowed, peak
//! normalised.
use niruaudio::dsp::{Biquad, Shape};
use std::path::{Path, PathBuf};

const RATE: f32 = 48000.0;

struct Cut {
    out: &'static str,
    set: &'static str,
    file: &'static str,
    /// High pass (Hz) and length (ms).
    hp: f32,
    ms: f32,
    /// Fade out over the last part (fraction of the length).
    fade: f32,
    /// Start at the onset (true) or at the file's start.
    at_onset: bool,
}

const CUTS: &[Cut] = &[
    // Attacks: finger.
    Cut {
        out: "attack-finger-1",
        set: "yamaha-rbx",
        file: "FingerBassYR SFZ+WAV-20190930/samples/finger/E.wav",
        hp: 400.0,
        ms: 30.0,
        fade: 0.7,
        at_onset: true,
    },
    Cut {
        out: "attack-finger-2",
        set: "karoryfer.black-and-blue-basses",
        file: "Samples/darkblack/reg/darkblack_a2_f_rr1.wav",
        hp: 400.0,
        ms: 30.0,
        fade: 0.7,
        at_onset: true,
    },
    // Attacks: pick.
    Cut {
        out: "attack-pick-1",
        set: "yamaha-rbx",
        file: "PickedBassYR SFZ+WAV-20190930/samples/pick/A.wav",
        hp: 400.0,
        ms: 30.0,
        fade: 0.7,
        at_onset: true,
    },
    Cut {
        out: "attack-pick-2",
        set: "karoryfer.black-and-blue-basses",
        file: "Samples/babyblue/reg/babyblue_e2_ff_rr1.wav",
        hp: 400.0,
        ms: 30.0,
        fade: 0.7,
        at_onset: true,
    },
    // Attacks: the Jazz Bass (both pickups) and flatwounds.
    Cut {
        out: "attack-jazz-1",
        set: "karoryfer.growlybass",
        file: "sustain/e2_f_rr1.wav",
        hp: 400.0,
        ms: 30.0,
        fade: 0.7,
        at_onset: true,
    },
    Cut {
        out: "attack-jazz-2",
        set: "karoryfer.growlybass",
        file: "sustain/a2_f_rr2.wav",
        hp: 400.0,
        ms: 30.0,
        fade: 0.7,
        at_onset: true,
    },
    Cut {
        out: "attack-flat-1",
        set: "karoryfer.swagbass",
        file: "notes/c2_f_rr1.wav",
        hp: 400.0,
        ms: 30.0,
        fade: 0.7,
        at_onset: true,
    },
    Cut {
        out: "attack-flat-2",
        set: "karoryfer.swagbass",
        file: "notes/g2_f_rr2.wav",
        hp: 400.0,
        ms: 30.0,
        fade: 0.7,
        at_onset: true,
    },
    // A string let go of.
    Cut {
        out: "release-1",
        set: "karoryfer.growlybass",
        file: "release/a2_rel_rr1.wav",
        hp: 250.0,
        ms: 100.0,
        fade: 0.6,
        at_onset: true,
    },
    Cut {
        out: "release-2",
        set: "karoryfer.swagbass",
        file: "release/a2_release_rr2.wav",
        hp: 250.0,
        ms: 100.0,
        fade: 0.6,
        at_onset: true,
    },
    Cut {
        out: "release-3",
        set: "karoryfer.black-and-blue-basses",
        file: "Samples/darkblack/rel/darkblack_a2_rel_rr1.wav",
        hp: 250.0,
        ms: 100.0,
        fade: 0.6,
        at_onset: true,
    },
    // Fingers moving on wound strings.
    Cut {
        out: "squeak-1",
        set: "karoryfer.swagbass",
        file: "noises/noise_fingering_rr1.wav",
        hp: 300.0,
        ms: 200.0,
        fade: 0.4,
        at_onset: true,
    },
    Cut {
        out: "squeak-2",
        set: "karoryfer.swagbass",
        file: "noises/noise_fingering_rr3.wav",
        hp: 300.0,
        ms: 200.0,
        fade: 0.4,
        at_onset: true,
    },
    // Dead notes and a hand landing on the strings.
    Cut {
        out: "dead-1",
        set: "karoryfer.swagbass",
        file: "noises/noise_mutedd_rr1.wav",
        hp: 60.0,
        ms: 80.0,
        fade: 0.6,
        at_onset: true,
    },
    Cut {
        out: "dead-2",
        set: "karoryfer.black-and-blue-basses",
        file: "Samples/darkblack/ghost/darkblack_a2_ghost_f_rr1.wav",
        hp: 60.0,
        ms: 80.0,
        fade: 0.6,
        at_onset: true,
    },
    Cut {
        out: "handmute-1",
        set: "karoryfer.swagbass",
        file: "noises/noise_mutedc_rr2.wav",
        hp: 60.0,
        ms: 80.0,
        fade: 0.6,
        at_onset: true,
    },
];

fn licence_is_cc0(dir: &Path) -> bool {
    let names = ["license", "LICENSE", "LICENSE.txt", "license.txt"];
    let mut files: Vec<PathBuf> = names.iter().map(|n| dir.join(n)).collect();
    // The FreePats archives hold one folder per set, each with its licence.
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                files.extend(names.iter().map(|n| e.path().join(n)));
            }
        }
    }
    let found: Vec<String> = files
        .iter()
        .filter_map(|f| std::fs::read_to_string(f).ok())
        .collect();
    !found.is_empty() && found.iter().all(|t| t.contains("CC0 1.0 Universal"))
}

fn resample(x: &[f32], from: f32) -> Vec<f32> {
    // Lanczos (a = 8); the sources are 44.1 or 48 kHz.
    if (from - RATE).abs() < 1.0 {
        return x.to_vec();
    }
    let ratio = from / RATE;
    let n = (x.len() as f32 / ratio) as usize;
    let a = 8i64;
    let sinc = |t: f32| {
        if t.abs() < 1e-6 {
            1.0
        } else {
            let p = std::f32::consts::PI * t;
            p.sin() / p
        }
    };
    (0..n)
        .map(|i| {
            let t = i as f32 * ratio;
            let c = t.floor() as i64;
            let mut acc = 0.0;
            for k in (c - a + 1)..=(c + a) {
                if k >= 0 && (k as usize) < x.len() {
                    let d = t - k as f32;
                    acc += x[k as usize] * sinc(d) * sinc(d / a as f32);
                }
            }
            acc
        })
        .collect()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let src = PathBuf::from(a.first().expect("SAMPLES_DIR"));
    let out = PathBuf::from(a.get(1).expect("OUT_DIR"));
    std::fs::create_dir_all(&out).unwrap();
    for c in CUTS {
        let set = src.join(c.set);
        assert!(licence_is_cc0(&set), "{}: no CC0 licence file", c.set);
        let path = set.join(c.file);
        let d = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let w = niruaudio::wav::parse(&d).unwrap();
        let x = resample(&w.channels[0], w.sample_rate as f32);
        let start = if c.at_onset {
            nirubass::analysis::onset(&x).saturating_sub((RATE * 0.001) as usize)
        } else {
            0
        };
        let len = (RATE * c.ms / 1000.0) as usize;
        let mut hp = [Biquad::default(), Biquad::default()];
        hp[0].design(Shape::HighPass, RATE, c.hp, 0.541, 0.0);
        hp[1].design(Shape::HighPass, RATE, c.hp, 1.307, 0.0);
        // Run the filters over the pre-roll so they start settled.
        let pre = start.saturating_sub(2400);
        let mut y: Vec<f32> = x[pre..(start + len).min(x.len())]
            .iter()
            .map(|v| {
                let u = hp[0].tick(*v);
                hp[1].tick(u)
            })
            .collect();
        y.drain(..start - pre);
        y.resize(len, 0.0);
        let fade_from = ((1.0 - c.fade) * len as f32) as usize;
        let rise = (RATE * 0.0005) as usize;
        for (i, v) in y.iter_mut().enumerate() {
            if i < rise {
                *v *= i as f32 / rise as f32;
            }
            if i >= fade_from {
                let t = (i - fade_from) as f32 / (len - fade_from) as f32;
                *v *= 0.5 + 0.5 * (std::f32::consts::PI * t).cos();
            }
        }
        let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9);
        // The transient's peak next to the note's own (the first 200 ms).
        let note_peak = x[start..(start + (RATE * 0.2) as usize).min(x.len())]
            .iter()
            .fold(0.0f32, |m, v| m.max(v.abs()))
            .max(1e-9);
        let bytes: Vec<u8> = y
            .iter()
            .flat_map(|v| (((v / peak) * 32000.0).round() as i16).to_le_bytes())
            .collect();
        std::fs::write(out.join(format!("{}.raw", c.out)), bytes).unwrap();
        println!(
            "{}\t{}/{}\t{} samples\tpeak {:.3} of the note's",
            c.out,
            c.set,
            c.file,
            len,
            peak / note_peak
        );
    }
}

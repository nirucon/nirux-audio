//! The listening set: synthetic drums before and after NIRUTRIGGER, as
//! 32-bit float WAVs (and the conga split as MIDI).
//!   cargo run --release -p nirutrigger --example listen -- OUTDIR [--library]
//! With --library, a KICK REPLACE demo also uses the first kick sample
//! found in ~/Music/Drum-machines (written to OUTDIR only, never shipped).
use nirutrigger::api::*;
use nirutrigger::testkit::{self, Drum};
use std::path::{Path, PathBuf};

const SR: f32 = 48000.0;

fn write(dir: &Path, name: &str, l: &[f32], r: &[f32]) {
    let p = dir.join(name);
    testkit::write_wav(&p, SR as u32, &[l, r]).expect("wav");
    println!("{}", p.display());
}

fn pair(
    dir: &Path,
    base: &str,
    preset: &str,
    x: &[f32],
    tweak: impl Fn(&mut Setup, &[Hit]) -> Vec<Hit>,
) {
    let mut s = Setup::factory(preset, SR).expect("preset");
    let hits = s.find_hits(&[x], SR, None);
    let hits = tweak(&mut s, &hits);
    let out = s.render(&hits, &[x], SR, x.len());
    write(dir, &format!("{base}-1-before.wav"), x, x);
    write(
        dir,
        &format!("{base}-2-after.wav"),
        &out.main[0],
        &out.main[1],
    );
    write(
        dir,
        &format!("{base}-3-trigger-only.wav"),
        &out.samples[0],
        &out.samples[1],
    );
    println!("  {preset}: {} hits", hits.len());
}

fn first_kick(root: &Path) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                stack.push(p);
            } else {
                let n = p.file_name()?.to_string_lossy().to_lowercase();
                if n.contains("kick") && (n.ends_with(".wav") || n.ends_with(".flac")) {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = PathBuf::from(
        a.first()
            .map(String::as_str)
            .unwrap_or("nirutrigger-listen"),
    );
    std::fs::create_dir_all(&dir).expect("dir");
    use Drum::*;
    let same = |_: &mut Setup, h: &[Hit]| h.to_vec();

    let kick = [
        (Kick, 1.0),
        (Kick, 0.0),
        (Kick, 0.35),
        (Kick, 0.0),
        (Kick, 0.0),
        (Kick, 0.0),
        (Kick, 0.7),
        (Kick, 0.25),
    ];
    let (k, _) = testkit::track(
        &kick,
        SR,
        70.0,
        4,
        12.0,
        10.0,
        0.6,
        -70.0,
        Some((Snare, -30.0)),
        3,
    );
    pair(&dir, "kick-sub", "Doom Kick Sub", &k, same);

    let snare = [
        (Snare, 0.0),
        (Snare, 0.3),
        (Snare, 0.0),
        (Snare, 0.0),
        (Snare, 1.0),
        (Snare, 0.0),
        (Snare, 0.25),
        (Snare, 0.0),
    ];
    let (s, _) = testkit::track(
        &snare,
        SR,
        96.0,
        4,
        8.0,
        18.0,
        0.6,
        -70.0,
        Some((Kick, -26.0)),
        4,
    );
    pair(&dir, "snare-noise-body", "Snare Body", &s, same);

    let toms = [(Tom, 0.9), (Tom, 0.6), (FloorTom, 0.8), (FloorTom, 0.6)];
    let (t, _) = testkit::track(&toms, SR, 100.0, 3, 10.0, 12.0, 0.6, -70.0, None, 5);
    pair(&dir, "toms-tone", "Tom Tone Boost", &t, same);

    let conga = [
        (CongaOpen, 0.8),
        (CongaMute, 0.6),
        (CongaSlap, 0.7),
        (CongaOpen, 0.5),
    ];
    let (c, _) = testkit::track(&conga, SR, 108.0, 4, 10.0, 10.0, 0.6, -70.0, None, 6);
    pair(&dir, "conga-split", "Conga Split 3", &c, |s, h| {
        s.auto_split(h, 3);
        s.find_hits(&[&c], SR, None)
    });
    // The split as one track per slot and as MIDI.
    let mut s3 = Setup::factory("Conga Split 3", SR).expect("preset");
    let h = s3.find_hits(&[&c], SR, None);
    s3.auto_split(&h, 3);
    let h = s3.find_hits(&[&c], SR, None);
    let out = s3.render(&h, &[&c], SR, c.len());
    for (i, sl) in out.slots.iter().take(3).enumerate() {
        write(
            &dir,
            &format!("conga-split-4-slot{}.wav", i + 1),
            &sl[0],
            &sl[1],
        );
    }
    let notes = to_midi(&h, &s3.notes(), SR);
    let mid = dir.join("conga-split-5.mid");
    std::fs::write(&mid, to_smf(&notes, SR, 108.0, 9)).expect("mid");
    println!("{}", mid.display());

    if a.iter().any(|x| x == "--library") {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        if let Some(p) = first_kick(&home.join("Music/Drum-machines")) {
            let mut s = Setup::factory("Kick Replace", SR).expect("preset");
            s.slots[0].source = Source::from_text(&p.to_string_lossy(), SR);
            let hits = s.find_hits(&[&k], SR, None);
            let out = s.render(&hits, &[&k], SR, k.len());
            write(&dir, "library-kick-replace.wav", &out.main[0], &out.main[1]);
            println!("  sample: {}", p.display());
        } else {
            println!("  no kick sample found under ~/Music/Drum-machines");
        }
    }
}

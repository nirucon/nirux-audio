//! Blind listening packs: `audiogate listen DIST OUTDIR`.
//!
//! Renders a one-minute multitrack (NIRUDRUMS, NIRUSYNTH bass, NIRUSOUNDSCAPES
//! pad) through the gate's CLAP host, then puts the mix through the
//! candidates of each comparison, matches every file to the same integrated
//! loudness (measured with ffmpeg's ebur128, an independent meter), shuffles
//! them under letters and writes the key apart. The owner's ears decide.

use crate::host::{Ev, Job, Lib};
use crate::sig::Rng;
use std::path::{Path, PathBuf};
use std::process::Command;

const SR: f64 = 48000.0;
const BPM: f64 = 120.0;
const BARS: usize = 30;
const TAIL_S: f64 = 2.0;
/// The level every file of a pack is matched to.
const TARGET_LUFS: f64 = -18.0;

fn beat(b: f64) -> usize {
    (b * 60.0 / BPM * SR) as usize
}

fn total() -> usize {
    beat(BARS as f64 * 4.0) + (TAIL_S * SR) as usize
}

/// A note from beat `at` lasting `len` beats.
fn note(ev: &mut Vec<(usize, Ev)>, at: f64, len: f64, key: i16, vel: f64) {
    ev.push((beat(at), Ev::NoteOn(key, vel)));
    ev.push((beat(at + len) - 1, Ev::NoteOff(key)));
}

/// Am F C G, two bars each: the roots (as bass notes) and the triads.
const ROOTS: [i16; 4] = [33, 29, 36, 31];
const TRIADS: [[i16; 3]; 4] = [[57, 60, 64], [53, 57, 60], [55, 60, 64], [55, 59, 62]];

fn drums() -> Vec<(usize, Ev)> {
    let mut ev = Vec::new();
    let mut rng = Rng::new(11);
    for bar in 0..BARS {
        let b = bar as f64 * 4.0;
        let fill = bar % 8 == 7;
        for k in [0.0, 1.5, 2.0] {
            note(&mut ev, b + k, 0.25, 36, 0.85 + 0.1 * rng.f());
        }
        for k in [1.0, 3.0] {
            note(&mut ev, b + k, 0.25, 38, 0.8 + 0.15 * rng.f());
        }
        for e in 0..8 {
            let acc = if e % 2 == 0 { 0.7 } else { 0.45 };
            note(&mut ev, b + e as f64 * 0.5, 0.25, 42, acc + 0.1 * rng.f());
        }
        if bar % 8 == 0 {
            note(&mut ev, b, 0.5, 49, 0.9);
        }
        if fill {
            for (i, t) in [45i16, 45, 43, 41].iter().enumerate() {
                note(&mut ev, b + 3.0 + i as f64 * 0.25, 0.25, *t, 0.8);
            }
        }
    }
    ev.sort_by_key(|e| e.0);
    ev
}

fn bass() -> Vec<(usize, Ev)> {
    let mut ev = Vec::new();
    for bar in 0..BARS {
        let root = ROOTS[(bar / 2) % 4];
        let b = bar as f64 * 4.0;
        for (k, (off, oct)) in [(0.0, 0), (1.5, 0), (2.0, 12), (3.0, 0), (3.5, 7)]
            .iter()
            .enumerate()
        {
            let len = if k == 0 { 1.25 } else { 0.4 };
            note(&mut ev, b + off, len, root + oct, 0.85);
        }
    }
    ev.sort_by_key(|e| e.0);
    ev
}

fn pad() -> Vec<(usize, Ev)> {
    let mut ev = Vec::new();
    for bar in (0..BARS).step_by(2) {
        for &k in &TRIADS[(bar / 2) % 4] {
            note(&mut ev, bar as f64 * 4.0, 7.9, k, 0.7);
        }
    }
    ev.sort_by_key(|e| e.0);
    ev
}

fn plugin(dist: &Path, name: &str) -> String {
    dist.join(format!("{name}.clap"))
        .to_string_lossy()
        .into_owned()
}

/// The factory preset state called `preset`, if there is one.
fn preset_state(lib: &Lib, preset: &str) -> Option<String> {
    let mut i = 0;
    while let Some(s) = lib.preset_state(i) {
        let name = s.lines().find_map(|l| {
            l.trim().strip_prefix("preset").map(|r| {
                r.trim_start_matches([' ', '='])
                    .trim()
                    .trim_matches('"')
                    .to_string()
            })
        });
        if name.as_deref() == Some(preset) {
            return Some(s);
        }
        i += 1;
    }
    None
}

type Stereo = (Vec<f32>, Vec<f32>);

/// Run `input` (or silence for an instrument) through a plugin with a
/// preset, latency removed.
fn run(
    dist: &Path,
    name: &str,
    preset: Option<&str>,
    input: Option<&Stereo>,
    events: &[(usize, Ev)],
) -> Stereo {
    let lib = Lib::open(&plugin(dist, name));
    let mut inst = lib.instance();
    if let Some(p) = preset {
        let s = preset_state(&lib, p).unwrap_or_else(|| panic!("{name}: no preset {p:?}"));
        assert!(inst.load(s.as_bytes()), "{name}: {p} does not load");
    }
    inst.activate(SR, 512);
    let lat = inst.latency() as usize;
    let n = total() + lat;
    let zero = vec![0.0f32; n];
    let (il, ir) = match input {
        Some((l, r)) => {
            let mut l = l.clone();
            let mut r = r.clone();
            l.resize(n, 0.0);
            r.resize(n, 0.0);
            (l, r)
        }
        None => (zero.clone(), zero),
    };
    let out = inst.render(&Job {
        in_l: &il,
        in_r: &ir,
        events,
        blocks: &[512],
        stopped: false,
    });
    let l = out.l[lat..lat + total()].to_vec();
    let r = out.r[lat..lat + total()].to_vec();
    (l, r)
}

fn add(mix: &mut Stereo, s: &Stereo, gain_db: f32) {
    let g = 10f32.powf(gain_db / 20.0);
    for i in 0..mix.0.len() {
        mix.0[i] += s.0[i] * g;
        mix.1[i] += s.1[i] * g;
    }
}

fn write_wav(path: &Path, s: &Stereo, float: bool) {
    let n = s.0.len();
    let (fmt, bits): (u16, u16) = if float { (3, 32) } else { (1, 24) };
    let bps = bits as u32 / 8;
    let data = n as u32 * 2 * bps;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&fmt.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&(SR as u32).to_le_bytes());
    b.extend_from_slice(&(SR as u32 * 2 * bps).to_le_bytes());
    b.extend_from_slice(&(2 * bps as u16).to_le_bytes());
    b.extend_from_slice(&bits.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    let mut rng = Rng::new(3);
    for i in 0..n {
        for x in [s.0[i], s.1[i]] {
            if float {
                b.extend_from_slice(&x.to_le_bytes());
            } else {
                // TPDF dither at 24 bits.
                let d = (rng.f() - rng.f()) as f32;
                let v = (x as f64 * 8_388_607.0 + d as f64)
                    .round()
                    .clamp(-8_388_608.0, 8_388_607.0) as i32;
                b.extend_from_slice(&v.to_le_bytes()[..3]);
            }
        }
    }
    std::fs::write(path, b).unwrap();
}

/// Integrated loudness and true peak, measured by ffmpeg (ebur128).
fn measure(path: &Path) -> (f64, f64) {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(path)
        .args(["-af", "ebur128=peak=true", "-f", "null", "-"])
        .output()
        .expect("ffmpeg is needed for the listening packs");
    let text = String::from_utf8_lossy(&out.stderr);
    let summary = text.rsplit("Summary:").next().unwrap_or("");
    let grab = |key: &str| {
        summary
            .lines()
            .find_map(|l| {
                l.trim().strip_prefix(key).map(|r| {
                    r.split_whitespace()
                        .next()
                        .unwrap_or("")
                        .parse::<f64>()
                        .ok()
                })
            })
            .flatten()
            .unwrap_or(f64::NAN)
    };
    (grab("I:"), grab("Peak:"))
}

struct Pack {
    dir: &'static str,
    title: &'static str,
    question: &'static str,
    /// (label, plugin, preset); plugin "" is the untreated mix.
    items: Vec<(&'static str, &'static str, &'static str)>,
}

fn packs() -> Vec<Pack> {
    vec![
        Pack {
            dir: "01-mix-saturation",
            title: "Mix saturation on the whole mix",
            question: "Which saturation do you want on a mix bus? Is any of the new NIRUDIST Mix circuits better than what NIRUTAPE and NIRUDIST Warm already do? Is any of them worse than no saturation?",
            items: vec![
                ("untreated mix", "", ""),
                ("NIRUDIST Mix Tape (Mix Tape Glue, new)", "NIRUDIST", "Mix Tape Glue"),
                ("NIRUDIST Mix Tube (Mix Tube Vocal, new)", "NIRUDIST", "Mix Tube Vocal"),
                ("NIRUDIST Mix Console (Mix Console Drums, new)", "NIRUDIST", "Mix Console Drums"),
                ("NIRUDIST Warm (Tape Bus Warmth)", "NIRUDIST", "Tape Bus Warmth"),
                ("NIRUTAPE Mix Bus Glue", "NIRUTAPE", "Mix Bus Glue"),
            ],
        },
        Pack {
            dir: "02-bus-glue",
            title: "Bus glue compression on the whole mix",
            question: "Which glue do you prefer? Do NIRUCOMP and NIRUSTRIP's bus compressors sound like a mix bus should (tighter, not smaller)?",
            items: vec![
                ("untreated mix", "", ""),
                ("NIRUCOMP Mix Bus Glue", "NIRUCOMP", "Mix Bus Glue"),
                ("NIRUSTRIP Mix Bus Glue Albion", "NIRUSTRIP", "Mix Bus Glue Albion"),
                ("NIRUSTRIP Mix Bus Glue Valve", "NIRUSTRIP", "Mix Bus Glue Valve"),
                ("NIRUSTRIP Mix Bus Iron Curtain", "NIRUSTRIP", "Mix Bus Iron Curtain"),
            ],
        },
        Pack {
            dir: "03-masterlab-styles",
            title: "NIRUMASTERLAB styles, loudness matched",
            question: "With the loudness taken away, do these styles still sound clearly different, and which would you choose for this music?",
            items: vec![
                ("Transparent Master", "NIRUMASTERLAB", "Transparent Master"),
                ("Doom Weight", "NIRUMASTERLAB", "Doom Weight"),
                ("Warm Reel to Reel", "NIRUMASTERLAB", "Warm Reel to Reel"),
                ("Darkwave Club", "NIRUMASTERLAB", "Darkwave Club"),
                ("Modern Pop Sheen", "NIRUMASTERLAB", "Modern Pop Sheen"),
                ("Concrete Bunker", "NIRUMASTERLAB", "Concrete Bunker"),
            ],
        },
        twins("04-twins-transparent", "Transparent Master", "Streaming Dynamic"),
        twins("05-twins-stoner", "Stoner Fuzz Desert", "Smoke Filled Reel"),
        twins("06-twins-darkwave", "Darkwave Club", "90s CD Era"),
        twins("07-twins-pagan", "Castle Keep", "Forest Ritual"),
        twins("08-twins-warm", "Transformer Warmth", "Singer Songwriter Warm"),
    ]
}

fn twins(dir: &'static str, a: &'static str, b: &'static str) -> Pack {
    Pack {
        dir,
        title: "Two NIRUMASTERLAB presets the audit found nearly identical",
        question:
            "Can you hear a difference? If not, one of the two can go or be made more distinct.",
        items: vec![(a, "NIRUMASTERLAB", a), (b, "NIRUMASTERLAB", b)],
    }
}

pub fn main(args: &[String]) {
    if args.len() < 2 {
        eprintln!("usage: audiogate listen DIST OUTDIR");
        std::process::exit(2);
    }
    let dist = PathBuf::from(&args[0]);
    let out = PathBuf::from(&args[1]);
    std::fs::create_dir_all(out.join("answers")).unwrap();
    let tmp = out.join(".work");
    std::fs::create_dir_all(&tmp).unwrap();

    eprintln!("rendering the multitrack");
    let dr = run(&dist, "NIRUDRUMS", Some("Driving Rock"), None, &drums());
    let bs = run(&dist, "NIRUSYNTH", Some("Cold Wave Bass"), None, &bass());
    let pd = run(
        &dist,
        "NIRUSOUNDSCAPES",
        Some("Cathedral Pad"),
        None,
        &pad(),
    );
    let mut mix: Stereo = (vec![0.0; total()], vec![0.0; total()]);
    // Each stem to about the same loudness first, then the balance.
    let mut stems = Vec::new();
    for (name, s, bal) in [
        ("drums", &dr, 0.0f64),
        ("bass", &bs, -2.0),
        ("pad", &pd, -6.0),
    ] {
        let p = tmp.join(format!("{name}.wav"));
        write_wav(&p, s, true);
        let (i, _) = measure(&p);
        assert!(
            i.is_finite() && i > -60.0,
            "{name} stem is silent ({i} LUFS)"
        );
        stems.push(format!("{name}: {i:.1} LUFS raw"));
        add(&mut mix, s, (-20.0 + bal - i) as f32);
    }
    std::fs::create_dir_all(out.join("stems")).unwrap();
    write_wav(&out.join("stems").join("mix-untreated.wav"), &mix, false);

    let mut key =
        String::from("NIRUX AUDIO listening packs: the key. Do not read before listening.\n\n");
    for (n, pack) in packs().iter().enumerate() {
        eprintln!("pack {}", pack.dir);
        let dir = out.join(pack.dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut rendered = Vec::new();
        for (label, plug, preset) in &pack.items {
            let s = if plug.is_empty() {
                mix.clone()
            } else {
                run(&dist, plug, Some(preset), Some(&mix), &[])
            };
            let p = tmp.join("m.wav");
            write_wav(&p, &s, true);
            let (i, _) = measure(&p);
            let g = 10f32.powf(((TARGET_LUFS - i) / 20.0) as f32);
            let s = (
                s.0.iter().map(|x| x * g).collect(),
                s.1.iter().map(|x| x * g).collect(),
            );
            rendered.push((*label, s, i));
        }
        // Shuffle under letters.
        let mut rng = Rng::new(1000 + n as u64);
        let mut order: Vec<usize> = (0..rendered.len()).collect();
        for i in (1..order.len()).rev() {
            let j = rng.range(0, i);
            order.swap(i, j);
        }
        key += &format!("{} ({})\n", pack.dir, pack.title);
        for (slot, &k) in order.iter().enumerate() {
            let letter = (b'A' + slot as u8) as char;
            let p = dir.join(format!("{letter}.wav"));
            write_wav(&p, &rendered[k].1, false);
            let (i, tp) = measure(&p);
            key += &format!(
                "  {letter} = {}  (was {:.1} LUFS, now {i:.1} LUFS, true peak {tp:.1} dBFS)\n",
                rendered[k].0, rendered[k].2
            );
        }
        key += "\n";
        std::fs::write(
            dir.join("QUESTION.txt"),
            format!("{}\n\n{}\n", pack.title, pack.question),
        )
        .unwrap();
    }
    key += &format!("Stems before balancing: {}\n", stems.join(", "));
    std::fs::write(out.join("answers").join("KEY.txt"), key).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    eprintln!("done: {}", out.display());
}

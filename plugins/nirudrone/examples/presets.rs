//! Makes the factory presets from `examples/presets.txt`:
//!   cargo run --release -p nirudrone --example presets
//!
//! A preset marked `keep` is a 1.x preset: its file is kept word for word
//! (old projects and the gate's fingerprints depend on it). The others are
//! key = value pairs on top of the defaults, and their Output is set so
//! each sits at the 1.x presets' median loudness with the level phrase
//! (`common/audition.rs`: BS.1770 integrated, F2 C3 F3 held, the Arc
//! off). Writes `presets/NN-stem.toml` (numbered in menu order) and
//! `presets/factory.rs`, and prints each preset's loudness and peak.
#[path = "common/audition.rs"]
mod audition;

use niruaudio::param::find;
use nirudrone::params::*;
use std::path::Path;

struct Def {
    stem: String,
    name: String,
    cat: String,
    keep: bool,
    comment: String,
    body: Vec<(String, String)>,
}

fn parse_defs(text: &str) -> Vec<Def> {
    let mut out: Vec<Def> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if let Some(h) = line.strip_prefix("==") {
            let f: Vec<&str> = h.split('|').map(str::trim).collect();
            out.push(Def {
                stem: f[0].into(),
                name: f[1].into(),
                cat: f[2].into(),
                keep: f.get(3) == Some(&"keep"),
                comment: String::new(),
                body: Vec::new(),
            });
            continue;
        }
        let d = out.last_mut().expect("a header first");
        if let Some(c) = line.strip_prefix('#') {
            d.comment = c.trim().into();
        } else {
            for kv in line.split_whitespace() {
                let (k, v) = kv.split_once('=').expect("key=value");
                d.body.push((k.into(), v.replace('_', " ")));
            }
        }
    }
    out
}

fn values_of(body: &[(String, String)], output: Option<f32>) -> Vec<f32> {
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    for (k, t) in body {
        let i = find(&PARAMS, k).unwrap_or_else(|| panic!("no parameter {k}"));
        v[i] = PARAMS[i]
            .parse(t)
            .unwrap_or_else(|| panic!("{k} = {t} does not parse"));
    }
    if let Some(o) = output {
        v[OUTPUT] = o;
    }
    v
}

fn level(v: &[f32]) -> (f32, f32) {
    let (l, r) = audition::level_render(v);
    (audition::lufs(&l, &r), audition::peak(&l, &r))
}

fn toml(d: &Def, output: f32) -> String {
    let mut s = format!(
        "# {}\nname = \"{}\"\ncategory = \"{}\"\n\n[params]\n",
        d.comment, d.name, d.cat
    );
    for (k, t) in &d.body {
        if t.parse::<f32>().is_ok() {
            s.push_str(&format!("{k} = {t}\n"));
        } else {
            s.push_str(&format!("{k} = \"{t}\"\n"));
        }
    }
    s.push_str(&format!("output = {output:.1}\n"));
    s
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("presets");
    let text =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/presets.txt"))
            .expect("presets.txt");
    let defs = parse_defs(&text);
    // The 1.x files, by stem.
    let mut old: Vec<(String, String)> = Vec::new();
    for e in std::fs::read_dir(&dir).expect("presets/") {
        let p = e.expect("entry").path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if let Some(stem) = name.strip_suffix(".toml") {
            let stem = stem.split_once('-').map_or(stem, |x| x.1).to_string();
            old.push((stem, std::fs::read_to_string(&p).expect("read")));
            std::fs::remove_file(&p).expect("remove");
        }
    }
    let kept = |stem: &str| {
        old.iter()
            .find(|(s, _)| s == stem)
            .map(|x| x.1.clone())
            .unwrap_or_else(|| panic!("no 1.x preset {stem}"))
    };
    // The 1.x loudness: the target is their median.
    let keep_levels: Vec<(String, f32)> = std::thread::scope(|sc| {
        let hs: Vec<_> = defs
            .iter()
            .filter(|d| d.keep)
            .map(|d| {
                let t = kept(&d.stem);
                sc.spawn(move || {
                    let p = niruaudio::preset::parse_preset(&PARAMS, &t, true);
                    (p.name, level(&p.values).0)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut ls: Vec<f32> = keep_levels.iter().map(|x| x.1).collect();
    ls.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let target = ls[ls.len() / 2];
    println!(
        "1.x median {target:.1} LUFS (from {:.1} to {:.1})",
        ls[0],
        ls[ls.len() - 1]
    );
    let outs: Vec<(f32, f32, f32)> = std::thread::scope(|sc| {
        let hs: Vec<_> = defs
            .iter()
            .map(|d| {
                sc.spawn(move || {
                    if d.keep {
                        return (f32::NAN, f32::NAN, f32::NAN);
                    }
                    let mut out = values_of(&d.body, None)[OUTPUT];
                    for _ in 0..3 {
                        let got = level(&values_of(&d.body, Some(out)));
                        if (got.0 - target).abs() < 0.15 {
                            break;
                        }
                        out = ((out + target - got.0) * 10.0).round() / 10.0;
                        out = out.clamp(-24.0, 12.0);
                    }
                    let got = level(&values_of(&d.body, Some(out)));
                    (out, got.0, got.1)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut list = String::from(
        "// The factory presets, in menu order (written by examples/presets.rs).\npub static FACTORY: &[&str] = &[\n",
    );
    for (k, (d, (out, lufs, pk))) in defs.iter().zip(&outs).enumerate() {
        let file = format!("{:02}-{}.toml", k + 1, d.stem);
        let body = if d.keep {
            let lv = keep_levels
                .iter()
                .find(|x| x.0 == d.name)
                .map_or(0.0, |x| x.1);
            println!("{:26} {:13} {lv:6.1} LUFS  (1.x, kept)", d.name, d.cat);
            kept(&d.stem)
        } else {
            println!(
                "{:26} {:13} {lufs:6.1} LUFS  peak {:6.1} dBFS  output {out:+.1} dB",
                d.name,
                d.cat,
                20.0 * pk.max(1e-9).log10()
            );
            toml(d, *out)
        };
        std::fs::write(dir.join(&file), body).expect("write");
        list.push_str(&format!(
            "    include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/presets/{file}\")),\n"
        ));
    }
    list.push_str("];\n");
    std::fs::write(dir.join("factory.rs"), list).expect("factory.rs");
}

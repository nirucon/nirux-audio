//! Makes the factory presets from `examples/presets.txt`:
//!   cargo run --release -p nirusvartsynth --example presets
//!
//! Each preset is key = value pairs on top of the defaults; its Output is
//! set so it sits at the suite's level (`common/audition.rs`: BS.1770
//! integrated, -18 LUFS on the level phrase: a bed of D2 and A2 and a slow
//! melody above it). Writes `presets/NN-stem.toml` (numbered in menu
//! order) and `presets/factory.rs`, and prints each preset's loudness,
//! peak, centroid and the melody's margin over the rest.
#[path = "common/audition.rs"]
mod audition;

use niruaudio::param::find;
use nirusvartsynth::params::*;
use std::path::Path;

struct Def {
    stem: String,
    name: String,
    cat: String,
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
    if output != 0.0 {
        s.push_str(&format!("output = {output:.1}\n"));
    }
    s
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("presets");
    let text =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/presets.txt"))
            .expect("presets.txt");
    let defs = parse_defs(&text);
    let target = audition::TARGET_LUFS;
    let outs: Vec<(f32, f32, f32, f32, f32)> = std::thread::scope(|sc| {
        let hs: Vec<_> = defs
            .iter()
            .map(|d| {
                sc.spawn(move || {
                    let mut out = values_of(&d.body, None)[OUTPUT];
                    for _ in 0..4 {
                        let got = level(&values_of(&d.body, Some(out)));
                        if (got.0 - target).abs() < 0.15 {
                            break;
                        }
                        out = ((out + target - got.0) * 10.0).round() / 10.0;
                        out = out.clamp(-24.0, 12.0);
                    }
                    let v = values_of(&d.body, Some(out));
                    let got = level(&v);
                    let (l, r) = audition::level_render(&v);
                    let c = audition::centroid(&audition::mono(&l, &r));
                    let m = audition::masking_margin(&v);
                    (out, got.0, got.1, c, m)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for e in std::fs::read_dir(&dir).expect("presets/") {
        let p = e.expect("entry").path();
        if p.extension().is_some_and(|x| x == "toml") {
            std::fs::remove_file(&p).expect("remove");
        }
    }
    let mut list = String::from(
        "// The factory presets, in menu order (written by examples/presets.rs).\npub static FACTORY: &[&str] = &[\n",
    );
    for (k, (d, (out, lufs, pk, c, m))) in defs.iter().zip(&outs).enumerate() {
        let file = format!("{:02}-{}.toml", k + 1, d.stem);
        println!(
            "{:28} {:15} {lufs:6.1} LUFS  peak {:6.1} dBFS  out {out:+5.1}  centroid {c:5.0} Hz  melody {m:+5.1} dB",
            d.name,
            d.cat,
            20.0 * pk.max(1e-9).log10(),
        );
        std::fs::write(dir.join(&file), toml(d, *out)).expect("write");
        list.push_str(&format!(
            "    include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/presets/{file}\")),\n"
        ));
    }
    list.push_str("];\n");
    std::fs::write(dir.join("factory.rs"), list).expect("factory.rs");
}

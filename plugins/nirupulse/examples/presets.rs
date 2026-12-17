//! Makes the factory kits from `examples/presets.txt`:
//!   cargo run --release -p nirupulse --example presets -- [OUT_DIR]
//!
//! Each kit is written as key = value pairs on top of the defaults with
//! every pad empty, with a short form: `@2` picks pad 2, and the keys
//! after it are that pad's (`src`, `lvl`, `rev`, `dly`, `pitch`, `dec`,
//! `tone`, `rvs`, `dist`, `ens`, `swl`, `pan`, `drv`, `swp`, `chk`,
//! `vel`, `vary`, `lay`, `out`). Values with spaces use `_`. The kit
//! named Init is the plain defaults. The master level is set so every kit
//! sits at the same loudness with the level phrase (`common/audition.rs`).
//! Writes `presets/NN-stem.toml` and `presets/factory.rs`, and prints
//! each kit's loudness, peak and its sub and treble shares.
use nirupulse as pulse;
#[path = "common/audition.rs"]
mod audition;

use niruaudio::param::find;
use pulse::params::*;

struct Def {
    stem: String,
    name: String,
    cat: String,
    comment: String,
    body: String,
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
                body: String::new(),
            });
            continue;
        }
        let d = out.last_mut().expect("a header first");
        if let Some(c) = line.strip_prefix('#') {
            d.comment = c.trim().into();
        } else {
            d.body.push(' ');
            d.body.push_str(line);
        }
    }
    out
}

fn alias(k: &str) -> Option<usize> {
    Some(match k {
        "src" => P_SOURCE,
        "lvl" => P_LEVEL,
        "rev" => P_REVERB,
        "dly" => P_DELAY,
        "pitch" => P_PITCH,
        "dec" => P_DECAY,
        "tone" => P_TONE,
        "rvs" => P_REVERSE,
        "dist" => P_DISTANCE,
        "ens" => P_ENSEMBLE,
        "swl" => P_SWELL,
        "pan" => P_PAN,
        "drv" => P_DRIVE,
        "swp" => P_SWEEP,
        "chk" => P_CHOKE,
        "vel" => P_VELSENS,
        "vary" => P_VARY,
        "lay" => P_LAYERS,
        "out" => P_OUTPUT,
        _ => return None,
    })
}

fn values(d: &Def) -> Vec<f32> {
    let mut v = defaults();
    if d.name == "Init" {
        return v;
    }
    for p in 0..PADS {
        v[pp(p, P_SOURCE)] = SRC_EMPTY as f32;
    }
    let mut pad: Option<usize> = None;
    for tok in d.body.split_whitespace() {
        if let Some(n) = tok.strip_prefix('@') {
            pad = Some(n.parse::<usize>().expect("pad number") - 1);
            continue;
        }
        let (k, val) = tok
            .split_once('=')
            .unwrap_or_else(|| panic!("{}: {tok}", d.name));
        let val = val.replace('_', " ");
        let id = match (pad, alias(k)) {
            (Some(p), Some(row)) => pp(p, row),
            _ => find(&PARAMS, k).unwrap_or_else(|| panic!("{}: no key {k}", d.name)),
        };
        let x = PARAMS[id]
            .parse(&val)
            .unwrap_or_else(|| panic!("{}: {k} = {val}", d.name));
        v[id] = x;
    }
    v
}

/// Set the master so the kit sits at the target with the level phrase.
fn level(v: &mut [f32]) -> (f32, f32) {
    v[MASTER] = -6.0;
    let mut got = 0.0;
    let mut pk = 0.0;
    for _ in 0..4 {
        let (l, r) = audition::level_render(v);
        got = audition::lufs(&l, &r);
        pk = audition::peak(&l, &r);
        let step = audition::TARGET_LUFS - got;
        if step.abs() < 0.15 {
            break;
        }
        v[MASTER] = (v[MASTER] + step).clamp(-24.0, 6.0);
    }
    (got, pk)
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/presets").into());
    let text =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/presets.txt"))
            .expect("presets.txt");
    let defs = parse_defs(&text);
    let results: Vec<(usize, String, String)> = std::thread::scope(|sc| {
        let hs: Vec<_> = defs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                sc.spawn(move || {
                    let mut v = values(d);
                    let (lufs, pk) = level(&mut v);
                    let (l, r) = audition::level_render(&v);
                    let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
                    let (hi, lo) = audition::bands(&mono, 40.0, 6000.0);
                    let line = format!(
                        "{:28} {:13} {lufs:6.1} LUFS  peak {:6.1} dBFS  master {:6.1}  <40 Hz {:4.1} %  >6 kHz {:4.1} %",
                        d.name,
                        d.cat,
                        20.0 * pk.log10(),
                        v[MASTER],
                        lo * 100.0,
                        hi * 100.0
                    );
                    let mut out = String::new();
                    if !d.comment.is_empty() {
                        out.push_str(&format!("# {}\n", d.comment));
                    }
                    out.push_str(&format!("name = {}\ncategory = {}\n\n[params]\n", quote(&d.name), quote(&d.cat)));
                    let body = niruaudio::preset::write(&PARAMS, &[], &v);
                    out.push_str(body.trim_start().trim_start_matches("[params]\n"));
                    (i, line, out)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut list = String::from("// The factory kits (written by examples/presets.rs from examples/presets.txt).\npub static FACTORY: &[&str] = &[\n");
    for (i, line, out) in results {
        let d = &defs[i];
        let file = format!("{:02}-{}.toml", i + 1, d.stem);
        std::fs::write(format!("{dir}/{file}"), out).expect("write");
        list.push_str(&format!("    include_str!(\"{file}\"),\n"));
        println!("{line}");
    }
    list.push_str("];\n");
    std::fs::write(format!("{dir}/factory.rs"), list).expect("factory.rs");
}

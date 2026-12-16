//! Makes the factory presets from `examples/presets.txt`:
//!   cargo run --release -p niru4tdarkness --example presets -- [OUT_DIR]
//!
//! Each preset is written as key = value pairs on top of the defaults,
//! with a short form: `@2` picks track 2, and the keys after it are that
//! track's (`src`, `var`, `dark`, `cut`, ...; see `alias`). Values with
//! spaces use `_`; key ranges take note names (C4 is 60). Snapshot 1 is
//! the preset itself; every `snap:` line is one more snapshot, made from
//! the preset with those changes. The master level is set so every preset
//! sits at the same loudness with the level phrase (`common/audition.rs`).
//! Prints the `FACTORY` list for `src/lib.rs`.
use niru4tdarkness as four_t;
#[path = "common/audition.rs"]
mod audition;

use four_t::params::*;
use niruaudio::param::{find, Kind};

struct Def {
    stem: String,
    name: String,
    cat: String,
    comment: String,
    base: String,
    snaps: Vec<String>,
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
                base: String::new(),
                snaps: Vec::new(),
            });
            continue;
        }
        let d = out.last_mut().expect("a header first");
        if let Some(c) = line.strip_prefix('#') {
            d.comment = c.trim().into();
        } else if let Some(s) = line.strip_prefix("snap:") {
            d.snaps.push(s.trim().into());
        } else if let Some(s) = d.snaps.last_mut() {
            s.push(' ');
            s.push_str(line);
        } else {
            d.base.push(' ');
            d.base.push_str(line);
        }
    }
    out
}

fn alias(k: &str) -> &str {
    match k {
        "src" => "source",
        "var" => "variant",
        "dark" => "darkness",
        "mot" => "motion",
        "len" => "length",
        "tex" => "texture",
        "cut" => "cutoff",
        "att" => "attack",
        "dec" => "decay",
        "sus" => "sustain",
        "rel" => "release",
        "oct" => "octave",
        "fx1a" => "fx1_amount",
        "fx2a" => "fx2_amount",
        "lo" => "key_lo",
        "hi" => "key_hi",
        "a" => "send_a",
        "b" => "send_b",
        "vel" => "velocity",
        "poly" => "poly",
        other => other,
    }
}

fn note(s: &str) -> Option<f32> {
    let b = s.as_bytes();
    let pc = match b.first()? {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let (sharp, rest) = if b.get(1) == Some(&b'#') {
        (1, &s[2..])
    } else {
        (0, &s[1..])
    };
    let oct: i32 = rest.parse().ok()?;
    Some(((oct + 1) * 12 + pc + sharp) as f32)
}

fn apply(values: &mut [f32], spec: &str) -> Result<(), String> {
    let mut track: Option<usize> = None;
    for tok in spec.split_whitespace() {
        if let Some(n) = tok.strip_prefix('@') {
            let n: usize = n.parse().map_err(|_| format!("bad track {tok}"))?;
            track = Some(n - 1);
            continue;
        }
        let (k, v) = tok.split_once('=').ok_or(format!("no value: {tok}"))?;
        let k = alias(k);
        let v = v.replace('_', " ");
        let id = track
            .and_then(|t| find(&PARAMS, &format!("t{}_{k}", t + 1)))
            .or_else(|| find(&PARAMS, k))
            .ok_or(format!("unknown key {k} ({tok})"))?;
        let p = &PARAMS[id];
        let x = if k == "key_lo" || k == "key_hi" {
            note(&v).or_else(|| v.parse().ok())
        } else if k == "variant" && v.parse::<u32>().is_err() {
            let t = track.ok_or("variant outside a track")?;
            let src = values[tp(t, T_SOURCE)] as usize;
            VARIANT_NAMES[src]
                .iter()
                .position(|n| *n == v)
                .map(|i| i as f32)
        } else {
            p.parse(&v)
        };
        values[id] = x.ok_or(format!("bad value {v} for {}", p.key))?;
    }
    Ok(())
}

fn text_of(id: usize, v: f32) -> String {
    let p = &PARAMS[id];
    let v = p.sanitize(v);
    match p.kind {
        Kind::Choice(o) => format!("\"{}\"", o[v as usize]),
        Kind::Toggle => if v >= 0.5 { "\"On\"" } else { "\"Off\"" }.into(),
        Kind::Float { .. } => {
            let s = format!("{v}");
            if s == "-0" {
                "0".into()
            } else {
                s
            }
        }
    }
}

fn data_hex(snaps: &[Vec<f32>]) -> String {
    let mut w = vec![0u32; DATA_LEN];
    w[0] = DATA_VERSION;
    let ids = snap_params();
    for (s, vals) in snaps.iter().enumerate().take(8) {
        let b = 1 + s * SNAP_WORDS;
        w[b] = 1;
        for (j, &id) in ids.iter().enumerate() {
            w[b + 1 + j] = PARAMS[id].sanitize(vals[id]).to_bits();
        }
    }
    w.iter().map(|x| format!("{x:08x}")).collect()
}

fn build(d: &Def) -> Result<(String, f32, f32), String> {
    let mut base = defaults();
    apply(&mut base, &d.base).map_err(|e| format!("{}: {e}", d.name))?;
    // Level the preset: the same trim on every track (the balance stays),
    // the master for what the trims cannot reach.
    let mut l = 0.0;
    for _ in 0..6 {
        let (a, b) = audition::level_render(&base, None);
        l = audition::lufs(&a, &b);
        if !l.is_finite() {
            return Err(format!("{}: silent with the level phrase", d.name));
        }
        let err = audition::TARGET_LUFS - l;
        if err.abs() < 0.2 {
            break;
        }
        let trim = base[tp(0, T_TRIM)];
        let t = ((trim + err).clamp(-12.0, 18.0) * 10.0).round() / 10.0;
        let rest = err - (t - trim);
        for k in 0..TRACKS {
            base[tp(k, T_TRIM)] = t;
        }
        base[MASTER] = ((base[MASTER] + rest).clamp(-12.0, 6.0) * 10.0).round() / 10.0;
    }
    let mut snaps = vec![base.clone()];
    for s in &d.snaps {
        let mut v = base.clone();
        apply(&mut v, s).map_err(|e| format!("{} snapshot: {e}", d.name))?;
        snaps.push(v);
    }
    let mut out = format!(
        "# {}\nname = \"{}\"\ncategory = \"{}\"\ndata = \"{}\"\n\n[params]\n",
        d.comment,
        d.name,
        d.cat,
        data_hex(&snaps)
    );
    let def = defaults();
    for (i, p) in PARAMS.iter().enumerate() {
        if p.sanitize(base[i]) != p.sanitize(def[i]) {
            out.push_str(&format!("{} = {}\n", p.key, text_of(i, base[i])));
        }
    }
    // It must read back exactly.
    let back = niruaudio::preset::parse_preset(&PARAMS, &out, true);
    for (i, p) in PARAMS.iter().enumerate() {
        if p.sanitize(back.values[i]) != p.sanitize(base[i]) {
            return Err(format!("{}: {} does not read back", d.name, p.key));
        }
    }
    Ok((out, l, base[tp(0, T_TRIM)] + base[MASTER]))
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/presets").into());
    let text =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/presets.txt"))
            .expect("presets.txt");
    let defs = parse_defs(&text);
    let mut names = std::collections::HashSet::new();
    for d in &defs {
        assert!(names.insert(d.name.clone()), "two presets named {}", d.name);
        assert!(!d.comment.is_empty(), "{} has no comment", d.name);
    }
    let results: Vec<Result<(String, f32, f32), String>> = std::thread::scope(|sc| {
        let hs: Vec<_> = defs
            .chunks(defs.len().div_ceil(8))
            .map(|ch| sc.spawn(move || ch.iter().map(build).collect::<Vec<_>>()))
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let mut bad = false;
    let mut list = String::new();
    for (i, (d, r)) in defs.iter().zip(results).enumerate() {
        match r {
            Ok((t, l, m)) => {
                let file = format!("{:02}-{}.toml", i + 1, d.stem);
                std::fs::write(format!("{dir}/{file}"), t).expect("write");
                println!(
                    "{file:40} {:12} {l:6.1} LUFS  trim {m:5.1}  snaps {}",
                    d.cat,
                    d.snaps.len() + 1
                );
                list.push_str(&format!("    include_str!(\"../presets/{file}\"),\n"));
            }
            Err(e) => {
                eprintln!("ERROR {e}");
                bad = true;
            }
        }
    }
    println!("\npub static FACTORY: &[&str] = &[\n{list}];");
    if bad {
        std::process::exit(1);
    }
}

//! The raw session on disk, so a pack can be made again (other trims, a
//! redo) after the editor was closed: `recording.wav` (32-bit float, as
//! recorded) and `session.txt` (the plan and where every hit is) in
//! `$XDG_DATA_HOME/nirux-audio/own-instruments/<NAME>/`. The owner's own
//! data: never in a repository.
use super::{Cell, Hit, Kind, Plan, Session};
use std::path::{Path, PathBuf};

/// The folder of a session named `name`.
pub fn dir_for(name: &str) -> Option<PathBuf> {
    super::sessions_dir().map(|d| d.join(super::file_name(name)))
}

fn esc(s: &str) -> String {
    s.replace(['\n', '\t'], " ")
}

/// Write `s` into `dir`.
pub fn save(s: &Session, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let wav = crate::wav::write(s.rate.round() as u32, 32, true, &s.audio);
    std::fs::write(dir.join("recording.wav"), wav).map_err(|e| e.to_string())?;
    let p = &s.plan;
    let mut t = String::from("# NIRUSAMPLE SAMPLE MY INSTRUMENT session\n");
    t.push_str(&format!("name\t{}\n", esc(&p.name)));
    t.push_str(&format!("kind\t{}\n", p.kind.key()));
    t.push_str(&format!(
        "zones\t{}\n",
        p.zones
            .iter()
            .map(|z| esc(z))
            .collect::<Vec<_>>()
            .join("\t")
    ));
    t.push_str(&format!("notes\t{}\t{}\t{}\n", p.lo, p.hi, p.step));
    t.push_str(&format!("grid\t{}\t{}\n", p.layers, p.rrs));
    t.push_str(&format!(
        "flags\t{}\t{}\t{}\n",
        p.sustains as u8, p.sort_layers as u8, p.denoise as u8
    ));
    for (c, h) in p.cells().iter().zip(&s.hits) {
        if let Some(h) = h {
            t.push_str(&format!(
                "hit\t{}\t{}\t{}\t{}\t{}\n",
                c.row, c.layer, c.rr, h.at, h.peak
            ));
        }
    }
    for o in &s.onsets {
        t.push_str(&format!("onset\t{o}\n"));
    }
    for e in &s.pass_ends {
        t.push_str(&format!("pass\t{e}\n"));
    }
    std::fs::write(dir.join("session.txt"), t).map_err(|e| e.to_string())
}

/// Read a session written by [`save`].
pub fn load(dir: &Path) -> Result<Session, String> {
    let text = std::fs::read_to_string(dir.join("session.txt")).map_err(|e| e.to_string())?;
    let bytes = std::fs::read(dir.join("recording.wav")).map_err(|e| e.to_string())?;
    let w = crate::wav::parse(&bytes)?;
    let mut p = Plan::default();
    p.zones.clear();
    let mut hits: Vec<(Cell, Hit)> = Vec::new();
    let mut onsets = Vec::new();
    let mut passes = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let num = |i: usize| f.get(i).and_then(|v| v.trim().parse::<f64>().ok());
        match f[0] {
            "name" => p.name = f.get(1).unwrap_or(&"").to_string(),
            "kind" => p.kind = Kind::from_key(f.get(1).unwrap_or(&"")).unwrap_or_default(),
            "zones" => {
                p.zones = f[1..]
                    .iter()
                    .filter(|z| !z.is_empty())
                    .map(|z| z.to_string())
                    .collect()
            }
            "notes" => {
                p.lo = num(1).unwrap_or(36.0) as u8;
                p.hi = num(2).unwrap_or(72.0) as u8;
                p.step = num(3).unwrap_or(3.0) as u8;
            }
            "grid" => {
                p.layers = num(1).unwrap_or(1.0) as u8;
                p.rrs = num(2).unwrap_or(1.0) as u8;
            }
            "flags" => {
                p.sustains = num(1) == Some(1.0);
                p.sort_layers = num(2) == Some(1.0);
                p.denoise = num(3) == Some(1.0);
            }
            "hit" => {
                let pk = f.get(5).and_then(|v| v.trim().parse::<f32>().ok());
                if let (Some(r), Some(l), Some(t), Some(at), Some(pk)) =
                    (num(1), num(2), num(3), num(4), pk)
                {
                    hits.push((
                        Cell {
                            row: r as usize,
                            layer: l as u8,
                            rr: t as u8,
                        },
                        Hit {
                            at: at as usize,
                            peak: pk,
                        },
                    ));
                }
            }
            "onset" => onsets.extend(num(1).map(|v| v as usize)),
            "pass" => passes.extend(num(1).map(|v| v as usize)),
            _ => {}
        }
    }
    let mut s = Session::new(p, w.sample_rate as f32);
    s.audio = w.channels;
    let cells = s.cells();
    for (c, h) in hits {
        if let Some(i) = cells.iter().position(|x| *x == c) {
            s.hits[i] = Some(h);
        }
    }
    s.onsets = onsets;
    s.pass_ends = passes;
    s.next = (0..s.hits.len()).find(|&i| s.hits[i].is_none());
    Ok(s)
}

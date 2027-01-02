//! The NIRU-INST pack of a session (the NIRU instrument pack format v1):
//!
//! * `<home>/<NAME>/NAME_NOTE[_vL][_rrT].wav`: 24-bit PCM at 48 kHz, all
//!   mono or all stereo, each starting at its attack (2 ms pre-roll) and
//!   keeping its tail; loops in the WAV `smpl` chunk.
//! * `pack.toml`: the name, the source, a description, the kind and the
//!   zones, how it sustains and its release.
//! * PERCUSSION also gets `NAME.sfz`: every zone on its own key at its own
//!   pitch (no key tracking), one shot, layers and round robins in turn.
//!   The pack is then read from the SFZ; the names stay as the spec has
//!   them, so the pack reads the same without it.
//!
//! A folder that is there already is never written over unless it was
//! made by SAMPLE MY INSTRUMENT for the same name (a `.ownsample` marker).
use super::process::Sample;
use super::{file_name, note_name, Kind, Plan};
use crate::audio::Audio;
use crate::meta::{self, Meta};
use std::path::{Path, PathBuf};

/// The rate of every pack file.
pub const RATE: u32 = 48_000;
/// The marker of a folder written here.
pub const MARKER: &str = ".ownsample";

/// What was written.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub dir: PathBuf,
    pub files: Vec<PathBuf>,
    pub stereo: bool,
}

/// The file name of a sample of `plan`.
pub fn sample_name(plan: &Plan, key: u8, layer: u8, rr: u8) -> String {
    let mut s = format!("{}_{}", file_name(&plan.name), note_name(key));
    if plan.layers() > 1 {
        s.push_str(&format!("_v{layer}"));
    }
    if plan.rrs() > 1 {
        s.push_str(&format!("_rr{rr}"));
    }
    s.push_str(".wav");
    s
}

/// The folder for `plan` under `home`: its name, or the name with -2, -3
/// when another pack has it.
pub fn target_dir(plan: &Plan, home: &Path) -> PathBuf {
    let base = file_name(&plan.name);
    for k in 1..1000 {
        let name = if k == 1 {
            base.clone()
        } else {
            format!("{base}-{k}")
        };
        let d = home.join(&name);
        if !d.exists() || d.join(MARKER).exists() {
            return d;
        }
    }
    home.join(format!("{base}-{}", std::process::id()))
}

fn at_rate(a: &Audio) -> Audio {
    let from = a.rate.round() as u32;
    if from == RATE || from == 0 {
        return Audio::new(RATE as f32, a.ch.clone());
    }
    Audio::new(
        RATE as f32,
        a.ch.iter()
            .map(|c| crate::resample::offline(c, from, RATE))
            .collect(),
    )
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// pack.toml for `plan`.
pub fn pack_toml(plan: &Plan, samples: &[Sample], source: &str) -> String {
    let rows = plan.rows();
    let mut t = String::new();
    t.push_str(&format!("name = \"{}\"\n", esc(plan.name.trim())));
    t.push_str(&format!("source = \"{}\"\n", esc(source)));
    let what = match plan.kind {
        Kind::Percussion => format!("{} zones", rows.len()),
        _ => format!(
            "{} notes, {} to {}",
            rows.len(),
            rows.first().map(|r| r.label.as_str()).unwrap_or(""),
            rows.last().map(|r| r.label.as_str()).unwrap_or("")
        ),
    };
    t.push_str(&format!(
        "description = \"{}: {what}, {} layers, {} takes. Sampled with SAMPLE MY INSTRUMENT.\"\n",
        plan.kind.label().to_lowercase(),
        plan.layers(),
        plan.rrs()
    ));
    t.push_str(&format!("kind = \"{}\"\n", plan.kind.key()));
    let zones: Vec<String> = match plan.kind {
        Kind::Percussion => rows
            .iter()
            .map(|r| format!("\"{}={}\"", esc(&r.label), note_name(r.key)))
            .collect(),
        _ => {
            let mut keys: Vec<u8> = samples.iter().map(|s| s.key).collect();
            keys.sort_unstable();
            keys.dedup();
            keys.iter()
                .map(|k| format!("\"{}\"", note_name(*k)))
                .collect()
        }
    };
    t.push_str(&format!("zones = [{}]\n", zones.join(", ")));
    match plan.kind {
        Kind::Percussion => {
            t.push_str("loop = \"none\"\nrelease_ms = 200\n");
        }
        Kind::Pitched if !plan.sustains => {
            t.push_str("loop = \"none\"\nrelease_ms = 400\n");
        }
        Kind::Pitched => t.push_str("loop = \"auto\"\nsustain = \"loop\"\nrelease_ms = 800\n"),
        Kind::Drone => t.push_str("loop = \"auto\"\nsustain = \"loop\"\nrelease_ms = 2500\n"),
    }
    t
}

/// The SFZ of a percussion pack.
pub fn percussion_sfz(plan: &Plan, samples: &[Sample]) -> String {
    let mut t = String::from(
        "// Made by NIRUSAMPLE, SAMPLE MY INSTRUMENT: every zone on its own key.\n\
         <group> loop_mode=one_shot pitch_keytrack=0\n",
    );
    let layers = plan.layers() as usize;
    let mut v: Vec<&Sample> = samples.iter().collect();
    v.sort_by_key(|s| (s.key, s.cell.layer, s.cell.rr));
    for s in v {
        let li = s.cell.layer as usize - 1;
        let lovel = li * 127 / layers + 1;
        let hivel = (li + 1) * 127 / layers;
        t.push_str(&format!(
            "<region> sample={} key={} pitch_keycenter={} lovel={lovel} hivel={hivel} seq_length={} seq_position={}\n",
            sample_name(plan, s.key, s.cell.layer, s.cell.rr),
            s.key,
            s.key,
            plan.rrs(),
            s.cell.rr
        ));
    }
    t
}

/// Write the pack of `samples` into `dir` (made when missing).
pub fn write_pack(
    plan: &Plan,
    samples: &[Sample],
    dir: &Path,
    source: &str,
) -> Result<Written, String> {
    if samples.is_empty() {
        return Err("nothing recorded yet".into());
    }
    if dir.exists() && !dir.join(MARKER).exists() {
        return Err(format!(
            "{} is another pack: not written over",
            dir.display()
        ));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // A new take of the same pack: the old files go first.
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let ext = p
                .extension()
                .map(|x| x.to_string_lossy().to_ascii_lowercase());
            if matches!(ext.as_deref(), Some("wav") | Some("sfz")) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    std::fs::write(
        dir.join(MARKER),
        b"made by NIRUSAMPLE SAMPLE MY INSTRUMENT\n",
    )
    .map_err(|e| e.to_string())?;
    let stereo = samples.iter().any(|s| {
        s.audio.channels() > 1
            && s.audio.ch[0]
                .iter()
                .zip(&s.audio.ch[1])
                .any(|(a, b)| (a - b).abs() > 1e-6)
    });
    let mut files = Vec::new();
    for s in samples {
        let mut a = at_rate(&s.audio);
        if stereo {
            a = a.to_stereo();
        } else {
            a = Audio::new(a.rate, vec![a.ch[0].clone()]);
        }
        let ratio = RATE as f64 / s.audio.rate.max(1.0) as f64;
        let mut m = Meta {
            name: format!("{} {}", plan.name.trim(), note_name(s.key)),
            category: match plan.kind {
                Kind::Percussion => "Percussion".into(),
                Kind::Pitched => "Instrument".into(),
                Kind::Drone => "Drone".into(),
            },
            tags: vec!["own instrument".into()],
            root: Some(s.key),
            ..Default::default()
        };
        if let Some((l0, l1, _)) = s.loop_pts {
            let l0 = (l0 as f64 * ratio) as u32;
            let l1 = ((l1 as f64 * ratio) as u32).min(a.len() as u32);
            if l1 > l0 + 1 {
                m.loop_points = Some((l0, l1));
            }
        }
        let name = sample_name(plan, s.key, s.cell.layer, s.cell.rr);
        let path = dir.join(&name);
        std::fs::write(&path, meta::write_wav24(&a, &m))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        files.push(path);
    }
    std::fs::write(dir.join("pack.toml"), pack_toml(plan, samples, source))
        .map_err(|e| e.to_string())?;
    if plan.kind == Kind::Percussion {
        let p = dir.join(format!("{}.sfz", file_name(&plan.name)));
        std::fs::write(&p, percussion_sfz(plan, samples)).map_err(|e| e.to_string())?;
    }
    Ok(Written {
        dir: dir.to_path_buf(),
        files,
        stereo,
    })
}

/// Check a written pack against the NIRU-INST spec: every file a 24-bit
/// 48 kHz WAV of one channel count, named as the spec says, starting at
/// its attack (at most 5 ms before the first sample over -40 dB of the
/// file's peak), and the pack reads in NIRUSAMPLE MULTI. Returns the
/// problems (empty: valid).
pub fn check_pack(dir: &Path) -> Vec<String> {
    let mut bad = Vec::new();
    let mut chans = None;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![format!("{}: cannot read", dir.display())];
    };
    let mut wavs: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "wav").unwrap_or(false))
        .collect();
    wavs.sort();
    if wavs.is_empty() {
        bad.push("no samples".into());
    }
    for p in &wavs {
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if crate::multi::pack::spec_name(&stem).is_none() {
            bad.push(format!("{stem}: not NAME_NOTE_vN_rrN"));
        }
        let Ok(bytes) = std::fs::read(p) else {
            bad.push(format!("{stem}: cannot read"));
            continue;
        };
        match meta::read_meta_file(p) {
            Ok((_, info)) => {
                if info.rate != RATE || info.bits != 24 {
                    bad.push(format!("{stem}: {} Hz {} bit", info.rate, info.bits));
                }
                if *chans.get_or_insert(info.channels) != info.channels {
                    bad.push(format!("{stem}: mono and stereo mixed"));
                }
            }
            Err(e) => bad.push(format!("{stem}: {e}")),
        }
        if let Ok(w) = crate::wav::parse(&bytes) {
            let m = &w.channels[0];
            let peak = m.iter().fold(0.0f32, |a, v| a.max(v.abs()));
            let thr = peak * 0.01;
            let first = m.iter().position(|v| v.abs() >= thr).unwrap_or(0);
            if first as f32 / RATE as f32 > 0.005 {
                bad.push(format!(
                    "{stem}: {:.1} ms before the attack",
                    first as f32 * 1000.0 / RATE as f32
                ));
            }
        }
    }
    if let Err(e) = crate::multi::pack::read(dir) {
        bad.push(format!("the pack does not read: {e}"));
    }
    bad
}

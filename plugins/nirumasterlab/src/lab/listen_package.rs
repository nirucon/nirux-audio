//! The listening package (Deliver page, LISTENING PACKAGE): from the last
//! render's digital masters, a folder "Listening package" beside the
//! deliverables with the tracks as FLAC (copied, or encoded from the WAV
//! masters with our FLAC encoder) or as Opus 160 (ffmpeg, as the Opus
//! export), their MD5 sums, the digital report (text, HTML, PDF) and an
//! offline HTML player with the PQ list, ISRC, CD-Text and loudness
//! (`nirumasterlab_core::package`). Runs on a thread of its own.
use crate::lab::app::App;
use nirumasterlab_core::package::{self, PackInfo, PackTrack};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// FLAC or Opus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Flac,
    Opus,
}

/// Make the package (on its own thread); the status line says where.
pub fn start(a: &Arc<App>, kind: Kind) {
    let a2 = a.clone();
    a.status("Making the listening package...");
    let _ = std::thread::Builder::new()
        .name("nirumasterlab-package".into())
        .spawn(move || {
            match make(&a2, kind) {
                Ok(dir) => a2.status(&format!("Listening package: {}", dir.display())),
                Err(e) => a2.status(&e),
            }
            a2.changed();
        });
}

fn audio_files(dir: &Path) -> (Vec<PathBuf>, &'static str) {
    let list = |ext: &str| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|d| {
                d.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| {
                        p.extension()
                            .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(ext))
                    })
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    };
    let flac = list("flac");
    if !flac.is_empty() {
        return (flac, "flac");
    }
    (list("wav"), "wav")
}

fn to_int(x: &[f32], bits: u32) -> Vec<i32> {
    let s = (1i64 << (bits - 1)) as f64;
    x.iter()
        .map(|v| ((*v as f64 * s).round().clamp(-s, s - 1.0)) as i32)
        .collect()
}

/// Make the package now; gives its folder.
pub fn make(a: &App, kind: Kind) -> Result<PathBuf, String> {
    let (found, p, lay) = {
        let st = a.state();
        let found = st.outcome.as_ref().map(|o| {
            (
                o.folder.clone(),
                o.reports.iter().find(|r| r.kind == "Digital").cloned(),
            )
        });
        (found, st.project.clone(), st.layout())
    };
    let (folder, report) = found.ok_or(
        "Render first (DELIVER, RENDER ALL): the package is made from the digital masters",
    )?;
    let report =
        report.ok_or("The last render made no digital masters: tick DIGITAL and render")?;
    let src_dir = folder.join("Digital");
    let (files, src_ext) = audio_files(&src_dir);
    if files.is_empty() {
        return Err(
            "No WAV or FLAC masters in the Digital folder: tick WAV or FLAC and render".into(),
        );
    }
    if kind == Kind::Opus && !nirumasterlab_core::codec::ffmpeg_has_opus() {
        return Err("Opus needs ffmpeg built with libopus: choose FLAC, or install it".into());
    }
    let dir = folder.join(match kind {
        Kind::Flac => "Listening package",
        Kind::Opus => "Listening package (Opus)",
    });
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut tracks = Vec::new();
    let mut format = String::new();
    for (k, f) in files.iter().enumerate() {
        let stem = f
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("{:02}", k + 1));
        let t = p.tracks.get(k);
        let title = t.map(|t| t.name()).unwrap_or_else(|| stem.clone());
        let (name, detail) = match (kind, src_ext) {
            (Kind::Flac, "flac") => {
                let name = format!("{stem}.flac");
                std::fs::copy(f, dir.join(&name)).map_err(|e| e.to_string())?;
                let d = nirumasterlab_core::decode::probe(f).ok();
                let detail = d
                    .map(|d| format!("FLAC {}-bit {} kHz", d.bits, d.rate as f64 / 1000.0))
                    .unwrap_or_else(|| "FLAC".into());
                (name, detail)
            }
            (Kind::Flac, _) => {
                let d = nirumasterlab_core::decode::decode_file(f)?;
                let bits = if d.bits == 0 {
                    24
                } else {
                    d.bits.clamp(16, 24)
                };
                let ch: Vec<Vec<i32>> = d.channels.iter().map(|c| to_int(c, bits)).collect();
                let meta = nirumasterlab_core::flac::FlacMeta {
                    vendor: format!("NIRUMASTERLAB {}", env!("CARGO_PKG_VERSION")),
                    tags: vec![
                        ("TITLE".into(), title.clone()),
                        ("TRACKNUMBER".into(), format!("{}", k + 1)),
                        ("ALBUM".into(), p.album.title.clone()),
                        ("ARTIST".into(), p.album.artist.clone()),
                    ]
                    .into_iter()
                    .filter(|(_, v)| !v.is_empty())
                    .collect(),
                    picture: None,
                };
                let bytes = nirumasterlab_core::flac::encode(&ch, d.rate, bits, &meta)?;
                let name = format!("{stem}.flac");
                std::fs::write(dir.join(&name), bytes).map_err(|e| e.to_string())?;
                (
                    name,
                    format!("FLAC {bits}-bit {} kHz", d.rate as f64 / 1000.0),
                )
            }
            (Kind::Opus, _) => {
                let d = nirumasterlab_core::decode::decode_file(f)?;
                let l = d.channels[0].clone();
                let r = d.channels.get(1).cloned().unwrap_or_else(|| l.clone());
                let (l, r) = if d.rate == 48_000 {
                    (l, r)
                } else {
                    nirumasterlab_core::src::convert_stereo(&l, &r, d.rate, 48_000)
                };
                let name = format!("{stem}.opus");
                let comments = vec![
                    ("TITLE".to_string(), title.clone()),
                    ("TRACKNUMBER".to_string(), format!("{}", k + 1)),
                    ("ALBUM".to_string(), p.album.title.clone()),
                    ("ARTIST".to_string(), p.album.artist.clone()),
                ];
                nirumasterlab_core::codec::encode_opus(&l, &r, 160, &comments, &dir.join(&name))?;
                (name, "Opus 160 kbit/s".to_string())
            }
        };
        if format.is_empty() {
            format = detail;
        }
        let path = dir.join(&name);
        let md5 = nirumasterlab_core::md5::file_hex(&path).map_err(|e| e.to_string())?;
        let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let row = report.rows.get(k);
        let span = lay.tracks.get(k);
        let a = row.map(|r| r.a.clone()).unwrap_or_default();
        let performer = t
            .map(|t| t.artist.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| p.album.artist.clone());
        tracks.push(PackTrack {
            number: k + 1,
            title,
            performer,
            isrc: t.map(|t| t.isrc.clone()).unwrap_or_default(),
            file: name,
            md5,
            bytes,
            seconds: row.map(|r| r.seconds).unwrap_or(a.seconds),
            cd_start: span.map(|s| s.index1).unwrap_or(0.0),
            pregap: span.map(|s| (s.index1 - s.pregap).max(0.0)).unwrap_or(0.0),
            lufs: a.integrated,
            true_peak: a.true_peak,
            lra: a.lra,
            plr: a.plr,
        });
    }
    // The digital report beside it.
    let mut reports = Vec::new();
    for ext in ["html", "pdf", "txt"] {
        let from = src_dir.join(format!("Report.{ext}"));
        if from.exists() {
            let name = format!("Report.{ext}");
            std::fs::copy(&from, dir.join(&name)).map_err(|e| e.to_string())?;
            reports.push(name);
        }
    }
    let info = PackInfo {
        title: p.album.title.clone(),
        artist: p.album.artist.clone(),
        upc: p.album.upc.clone(),
        catalog: p.album.catalog.clone(),
        label: p.album.label.clone(),
        created: report.created.clone(),
        format,
        reports,
    };
    package::write(&dir, &info, &tracks)?;
    Ok(dir)
}

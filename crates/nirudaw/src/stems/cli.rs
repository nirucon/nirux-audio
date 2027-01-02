//! `nirudaw stems`: the models (status, install, remove) and a split of
//! an audio file from the command line.
use super::{installed, model_dir, Kind, MODELS};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

fn kind_of(a: Option<&String>) -> Result<Kind, String> {
    match a.map(String::as_str) {
        None | Some("4") | Some("4stems") => Ok(Kind::Four),
        Some("5") | Some("5stems") => Ok(Kind::Five),
        Some(o) => Err(format!("model {o:?}: 4 or 5")),
    }
}

fn mb(b: u64) -> String {
    format!("{:.0} MB", b as f64 / 1e6)
}

fn status() -> String {
    let mut s = String::new();
    for m in &MODELS {
        let on = installed(m.kind);
        s += &format!(
            "{}  {}  {}  download {}, on disk {}  {}\n",
            m.id,
            m.sources.join(" "),
            if on { "installed" } else { "not installed" },
            mb(m.bytes),
            mb(m.files.iter().map(|f| f.2).sum()),
            model_dir(m.kind).display()
        );
    }
    s
}

pub fn run_text(args: &[String]) -> Result<String, String> {
    match args.first().map(String::as_str) {
        None | Some("status") => Ok(status()),
        Some("install") => {
            let k = kind_of(args.get(1))?;
            if installed(k) {
                return Ok(format!("{} is installed\n", k.spec().id));
            }
            let total = k.spec().bytes;
            eprintln!(
                "fetching {} ({}) from {}",
                k.spec().id,
                mb(total),
                k.spec().url
            );
            let last = std::cell::Cell::new(0u64);
            let cancel = AtomicBool::new(false);
            super::install(
                k,
                &|b| {
                    let pct = b * 100 / total.max(1);
                    if pct / 10 != last.get() / 10 {
                        eprintln!("  {pct} %");
                    }
                    last.set(pct);
                },
                &cancel,
            )?;
            Ok(format!(
                "installed {} in {}\n",
                k.spec().id,
                model_dir(k).display()
            ))
        }
        Some("remove") => {
            let k = kind_of(args.get(1))?;
            super::remove(k)?;
            Ok(format!("removed {}\n", k.spec().id))
        }
        Some("split") => split(&args[1..]),
        Some(o) => Err(format!(
            "stems {o:?}: status, install [4|5], remove [4|5], split FILE"
        )),
    }
}

/// `split FILE [--model 4|5] [--out DIR] [--threads N]`: the stems as
/// 32-bit float WAVs next to the file (or in DIR), with the time taken.
fn split(args: &[String]) -> Result<String, String> {
    let mut file = None;
    let mut kind = Kind::Four;
    let mut out: Option<PathBuf> = None;
    let mut threads = super::default_threads();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--model" => {
                kind = kind_of(args.get(i + 1))?;
                i += 1;
            }
            "--out" => {
                out = args.get(i + 1).map(PathBuf::from);
                i += 1;
            }
            "--threads" => {
                threads = args
                    .get(i + 1)
                    .and_then(|t| t.parse().ok())
                    .ok_or("--threads N")?;
                i += 1;
            }
            a => file = Some(PathBuf::from(a)),
        }
        i += 1;
    }
    let file = file.ok_or("which file?")?;
    if !installed(kind) {
        return Err(format!(
            "the model is not installed: nirudaw stems install {}",
            if kind == Kind::Five { "5" } else { "4" }
        ));
    }
    super::lower_priority();
    let t0 = std::time::Instant::now();
    let model = super::load(kind)?;
    let t_load = t0.elapsed().as_secs_f64();
    let (chans, rate) = niruaudio::audiofile::decode(&file)?;
    let chans: Vec<Vec<f32>> = chans.into_iter().take(2).collect();
    let secs = chans.first().map(|c| c.len()).unwrap_or(0) as f64 / rate.max(1) as f64;
    let ctl = super::split::Control::default();
    ctl.threads.store(threads, Ordering::Relaxed);
    let t1 = std::time::Instant::now();
    let stems = super::split::separate(&model, &chans, rate, &ctl)?.ok_or("cancelled")?;
    let t_split = t1.elapsed().as_secs_f64();
    let dir = out.unwrap_or_else(|| file.parent().map(PathBuf::from).unwrap_or_default());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "split".into());
    let mut s = String::new();
    for (src, st) in model.sources.iter().zip(&stems) {
        let p = dir.join(format!("{stem}-{}.wav", src.to_lowercase()));
        let refs: Vec<&[f32]> = st.iter().map(|c| c.as_slice()).collect();
        crate::engine::media::write_wav_f32(&p, rate, &refs)?;
        s += &format!("{}\n", p.display());
    }
    s += &format!(
        "{:.1} s of audio: model loaded in {t_load:.1} s, split in {t_split:.1} s with {threads} threads ({:.2} s per s of audio)\n",
        secs,
        t_split / secs.max(1e-9)
    );
    Ok(s)
}

pub fn run(args: &[String]) -> i32 {
    match run_text(args) {
        Ok(t) => {
            print!("{t}");
            0
        }
        Err(e) => {
            eprintln!("nirudaw: {e}");
            1
        }
    }
}

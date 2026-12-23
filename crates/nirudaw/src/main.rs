//! The `nirudaw` command: the UI (no arguments), the engine
//! (`--engine`) and headless commands for scripts and tests.
use nirudaw::control;
use nirudaw::engine::{host, media};
use nirudaw::ipc::{ExportFormat, ExportSpec, ExportWhat, Template};
use nirudaw::project;
use nirudaw::tempo::TempoMap;
use std::path::{Path, PathBuf};

const HELP: &str = "nirudaw: the lean DAW of the NIRUX audio suite

  nirudaw                    the DAW (starts the engine when it is not running)
  nirudaw --engine [DIR]     the engine process (with the project in DIR)
  nirudaw new NAME [--template empty|synth|ensamverk]
  nirudaw render DIR OUT.wav [--from BEAT] [--to BEAT]
  nirudaw export DIR [--midi|--stems|--album [--gap SECS]] [--flac|--wav32|--mp3|--mp3-v0] [--artist NAME] [--normalize LUFS]
  nirudaw rpp DIR            REAPER project (DIR/NAME.RPP)
  nirudaw info DIR
  nirudaw devices
  nirudaw loopback-test [--device ID] [--out N] [--in N] [--second OUT,IN | --one-cable]
                        [--latency FRAMES] [--runs N] [--report FILE] [--json] [--no-save]
                             a cable from output N to input N: round trip, record
                             alignment, reamp, punch, crossfades, polarity, groups
                             (exit 0 PASS, 1 FAIL, 3 nothing came back, 2 cannot run)
  nirudaw ctl CMD...         talk to the running engine: play, stop, toggle,
                             record, stoprecord, retake, locate BEAT, undo, redo,
                             save, status, project, projects, capture, panic,
                             import-midi FILE [BEAT], export-midi,
                             new NAME [TEMPLATE], open DIR, clock MODE,
                             clockport NAME, clockports,
                             op JSON, send JSON (any message), quit
  nirudaw --version | --help
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]).to_vec();
    let code = match args.first().map(String::as_str) {
        None => nirudaw::ui::run(&args),
        Some("--engine") => control::run_engine(&rest),
        Some("--version" | "-V") => {
            println!("nirudaw {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some("--help" | "-h" | "help") => {
            print!("{HELP}");
            0
        }
        Some("new") => cmd_new(&rest),
        Some("render") => cmd_render(&rest),
        Some("export") => cmd_export(&rest),
        Some("rpp") => cmd_rpp(&rest),
        Some("info") => cmd_info(&rest),
        Some("devices") => cmd_devices(),
        Some("ctl") => control::ctl(&rest),
        Some("loopback-test") => control::loopback::cli(&rest),
        Some(a) if a.starts_with('-') => nirudaw::ui::run(&args),
        Some(a) => {
            eprintln!("nirudaw: unknown command {a:?} (see --help)");
            2
        }
    };
    std::process::exit(code);
}

fn fail(e: impl std::fmt::Display) -> i32 {
    eprintln!("nirudaw: {e}");
    1
}

/// The value after `flag`.
fn opt<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn positional(args: &[String]) -> Vec<&str> {
    let mut v = Vec::new();
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if a.starts_with("--") {
            skip = matches!(a.as_str(), "--template" | "--from" | "--to" | "--normalize");
            continue;
        }
        v.push(a.as_str());
    }
    v
}

fn cmd_new(args: &[String]) -> i32 {
    let Some(name) = positional(args).first().copied() else {
        return fail("new NAME [--template empty|synth|ensamverk]");
    };
    let t = match opt(args, "--template").unwrap_or("empty") {
        "empty" => Template::Empty,
        "synth" => Template::SynthAndAudio,
        "ensamverk" => Template::Ensamverk,
        other => return fail(format!("no template {other:?}")),
    };
    match project::create(name, t) {
        Ok((dir, _)) => {
            println!("{}", dir.display());
            0
        }
        Err(e) => fail(e),
    }
}

fn load(dir: &str) -> Result<(PathBuf, nirudaw::model::Project), String> {
    let d = PathBuf::from(dir);
    project::load(&d, false).map(|p| (d, p))
}

fn cmd_render(args: &[String]) -> i32 {
    let pos = positional(args);
    let (Some(dir), Some(out)) = (pos.first(), pos.get(1)) else {
        return fail("render DIR OUT.wav [--from BEAT] [--to BEAT]");
    };
    let (dir, p) = match load(dir) {
        Ok(x) => x,
        Err(e) => return fail(e),
    };
    let rate = p.sample_rate;
    let tm = TempoMap::new(&p.time, rate);
    let from: f64 = opt(args, "--from")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    let to: f64 = opt(args, "--to")
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| p.end_beat(&tm).max(from + 1.0));
    let s0 = tm.beat_to_sample(from).round() as i64;
    let s1 = tm.beat_to_sample(to).round() as i64;
    let frames = (s1 - s0).max(1) as usize;
    let t0 = std::time::Instant::now();
    let (l, r) = host::render(&p, &dir, rate as f32, s0, frames, 512);
    if let Err(e) = media::write_wav_f32(Path::new(out), rate, &[&l, &r]) {
        return fail(e);
    }
    eprintln!(
        "nirudaw: rendered {:.1} s in {:.2} s",
        frames as f64 / rate as f64,
        t0.elapsed().as_secs_f64()
    );
    0
}

fn cmd_export(args: &[String]) -> i32 {
    let Some(dir) = positional(args).first().copied() else {
        return fail("export DIR [--stems] [--flac|--wav32|--mp3|--mp3-v0] [--artist NAME] [--normalize LUFS]");
    };
    let (dir, p) = match load(dir) {
        Ok(x) => x,
        Err(e) => return fail(e),
    };
    let has = |f: &str| args.iter().any(|a| a == f);
    if has("--midi") {
        // The project's MIDI as a standard MIDI file (format 1).
        let Some(bytes) = nirudaw::smf::write_project(&p) else {
            return fail("no MIDI clips in the project");
        };
        let out = dir.join("export");
        if let Err(e) = std::fs::create_dir_all(&out) {
            return fail(e.to_string());
        }
        let path = nirudaw::smf::free_name(&out, &p.name);
        return match std::fs::write(&path, bytes) {
            Ok(()) => {
                println!("{}", path.display());
                0
            }
            Err(e) => fail(e.to_string()),
        };
    }
    let spec = ExportSpec {
        what: if has("--stems") {
            ExportWhat::Stems
        } else if has("--album") {
            ExportWhat::Album
        } else {
            ExportWhat::Mix
        },
        format: if has("--flac") {
            ExportFormat::Flac24
        } else if has("--mp3") {
            ExportFormat::Mp3Cbr320
        } else if has("--mp3-v0") {
            ExportFormat::Mp3V0
        } else if has("--wav32") {
            ExportFormat::Wav32f
        } else {
            ExportFormat::Wav24
        },
        range: None,
        normalize: opt(args, "--normalize").and_then(|v| v.parse().ok()),
        tail: true,
        dir: None,
        artist: opt(args, "--artist")
            .map(|s| s.to_string())
            .or_else(|| Some(nirudaw::devices::Settings::load().artist)),
        gap: opt(args, "--gap")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0),
    };
    let mut last = -1i32;
    let mut progress = |f: f32| {
        let pc = (f * 100.0) as i32;
        if pc / 10 != last / 10 {
            last = pc;
            eprint!("\rexport {pc:3}%");
        }
    };
    match nirudaw::export::export_report(&p, &dir, &spec, &mut progress) {
        Ok(r) => {
            eprintln!();
            println!("{}", r.message());
            for f in &r.files {
                println!("{}", f.display());
            }
            0
        }
        Err(e) => fail(e),
    }
}

fn cmd_rpp(args: &[String]) -> i32 {
    let Some(dir) = positional(args).first().copied() else {
        return fail("rpp DIR");
    };
    match load(dir).and_then(|(d, p)| nirudaw::rpp::write(&p, &d)) {
        Ok(f) => {
            println!("{}", f.display());
            0
        }
        Err(e) => fail(e),
    }
}

fn cmd_info(args: &[String]) -> i32 {
    let Some(dir) = positional(args).first().copied() else {
        return fail("info DIR");
    };
    let (_, p) = match load(dir) {
        Ok(x) => x,
        Err(e) => return fail(e),
    };
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let end = p.end_beat(&tm);
    println!("{}", p.name);
    println!(
        "{} Hz, {} BPM, {}/{}, {} ({})",
        p.sample_rate,
        p.time.tempo.first().map(|t| t.bpm).unwrap_or(120.0),
        p.time.meter.first().map(|m| m.num).unwrap_or(4),
        p.time.meter.first().map(|m| m.den).unwrap_or(4),
        tm.format(end),
        nirudaw::tempo::format_secs(tm.beat_to_secs(end)),
    );
    for t in &p.tracks {
        let plugins: Vec<String> = t.slots().map(|s| s.plugin.clone()).collect();
        println!(
            "  {:>3} {:<16} {:<10} {:>3} clips  {}",
            t.id,
            t.name,
            format!("{:?}", t.kind).to_lowercase(),
            t.clips.len(),
            plugins.join(" ")
        );
    }
    for q in &p.parts {
        println!(
            "  part {:<10} {} .. {}{}",
            q.name,
            tm.format(q.start),
            tm.format(q.end),
            if q.hold { " hold" } else { "" }
        );
    }
    for o in niruio::clockout::outputs() {
        println!("clock  {o}");
    }
    0
}

fn cmd_devices() -> i32 {
    let profiles = nirudaw::devices::Profiles::load();
    for d in nirudaw::devices::list() {
        let i = nirudaw::devices::info(&d);
        println!(
            "{:<6} {:<40} in {:>2} out {:>2}{}{}",
            i.backend,
            i.id,
            i.inputs,
            i.outputs,
            if i.bluetooth { " bluetooth" } else { "" },
            if profiles.last.as_deref() == Some(i.id.as_str()) {
                " (in use)"
            } else {
                ""
            }
        );
    }
    0
}

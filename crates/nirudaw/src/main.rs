//! The `nirudaw` command: the UI (no arguments), the engine
//! (`--engine`) and headless commands for scripts and tests.
use nirudaw::control;
use nirudaw::engine::{host, media};
use nirudaw::ipc::Template;
use nirudaw::project;
use nirudaw::tempo::TempoMap;
use std::path::{Path, PathBuf};

const HELP: &str = "nirudaw: the lean DAW of the NIRUX audio suite

  nirudaw                    the DAW (starts the engine when it is not running)
  nirudaw --engine [DIR]     the engine process (with the project in DIR)
  nirudaw new NAME [--template empty|synth|ensamverk|TEMPLATE]
                             TEMPLATE: one of your project templates
  nirudaw templates          your project templates (SAVE PROJECT AS TEMPLATE)
  nirudaw new NAME --audio FILE [--dir DIR]
                             a project with FILE on an audio track (in DIR)
  nirudaw open DIR [--no-ui] open the project in DIR (the running engine
                             opens it, or one starts with it) and the DAW
  nirudaw render DIR OUT.wav [--from BEAT] [--to BEAT]
  nirudaw export DIR [--midi|--stems|--album [--gap SECS]] [--flac|--wav32|--mp3|--mp3-v0] [--artist NAME] [--normalize LUFS]
                 [--range project|loop|BEAT:BEAT] [--songs all|1,3] [--parts all|1,2] [--tail auto|off|SECS]
                 [--wav16|--flac16 [--shaped]] [--rate 44100|48000] [--level-songs] [--ceiling DBTP]
                 [--bundle bandcamp|streaming|mp3|cd|vinyl|tape|all] [--versions all|A,C] [--check]
                 [--markers] [--sides 12-33|12-45|10-33|7-45|c46|c60|c90] [--album-file]
                 [--picked 'A,B' [--sound fx|dry|master]] [--each-clip TRACK|all]
                 [--bus-stems] [--only 'A,B'] [--stems-master]
                 [--genre dark-ambient|pagan|death-industrial|doom|black-metal]
                 [--queue] [--recipe NAME]
                             the mix, a range, songs, parts, markers or sides one file
                             each, stems, picked tracks, each clip, the deliverables;
                             --versions: one file per stored mix version; --check:
                             RELEASE CHECK only; --queue: the project's export queue
  nirudaw rpp DIR            REAPER project (DIR/NAME.RPP)
  nirudaw info DIR
  nirudaw disk DIR           what takes the project folder's space
  nirudaw collect DIR        copy files plugins use from outside into DIR/media/collected
  nirudaw archive DIR [OUT]  pack the project (FLAC, only what it uses) into a new folder
  nirudaw devices
  nirudaw timing DIR --tracks 'A,B' [--guide TRACK] [--reference grid|local|track:NAME]
                 [--range BEAT:BEAT]... [--songs A,B]
                             the timing check per song: hits, p50, p90, over 20 and 30 ms
  nirudaw quantize DIR --tracks 'A,B' [--guide TRACK] [--preset NAME] [--reference ...]
                   [--strength %] [--window %] [--only-off-by MS] [--groove-bars N]
                   [--flam-guard MS] [--grid 1/16] [--source drums|bass|guitar]
                   [--range BEAT:BEAT]... [--songs A,B] [--apply]
                             QUANTIZE AUDIO as APPLY does (without --apply: what moves)
  nirudaw tempo-from DIR --tracks 'A,B' [--range BEAT:BEAT]... [--songs A,B]
                     [--smooth BARS] [--edges outside|inside] [--apply]
                             the tempo map from the playing on those tracks
  nirudaw stems [status|install [4|5]|remove [4|5]]
                             STEM SPLIT's models (fetched once, about 146 or 183 MB)
  nirudaw stems split FILE [--model 4|5] [--out DIR] [--threads N]
                             a file split into vocals, drums, bass, (piano,) other
  nirudaw bass-sounds [--reaper DIR]
                             the NIRUBASS sounds, their chains and the captures
                             they play here; --reaper: as REAPER FX chains in DIR
  nirudaw bass-follow DIR --rhythm TRACK|none --pitch TRACK|key --style NAME
                      [--to TRACK] [--range BEAT:BEAT]... [--songs A,B] [--parts A,B]
                      [--density %] [--octave auto|low|mid|high|pops] [--fills on|off]
                      [--humanize %] [--strict %] [--tuning E4|E5|B4|B5|F#4|F#5]
                      [--keyswitches on|off] [--chord PART=ROOT]... [--key K]
                      [--seed N] [--list] [--apply]
                             BASS FOLLOW: a bass line from the kick or the guitar
                             (without --apply: what it hears and would write)
  nirudaw trigger DIR --tracks 'A,B' [--guide TRACK|sum] [--range BEAT:BEAT]
                  [--preset NAME] [--slot NAME=SOURCE]... [--auto-split N]
                  [--mode layer|replace|fill] [--sensitivity %] [--retrigger MS]
                  [--flam MS] [--key TRACK] [--mix %]
                  [--to plugin|audio|audio-per-slot|midi|replace] [--list] [--apply]
                             TRIGGER: samples or synth layers on the drum hits
                             (without --apply: the hits per song and per slot)
  nirudaw --bench [DIR] [--json]
                             how NIRUDAW runs here: processor, DSP load per
                             track, UI frame times, start (DIR: that project)
  nirudaw loopback-test [--device ID] [--out N] [--in N] [--second OUT,IN | --one-cable]
                        [--latency FRAMES] [--runs N] [--report FILE] [--json] [--no-save]
                             a cable from output N to input N: round trip, record
                             alignment, reamp, punch, crossfades, polarity, groups
                             (exit 0 PASS, 1 FAIL, 3 nothing came back, 2 cannot run)
  nirudaw rtbench [--frames N] [--secs S] [--tracks N] [--armed N] [--load N]
                  [--workers N|auto] [--prio N] [--cpu-wake US] [--no-record] [--jack] [--json]
                  [--anticipative] [--ahead-ms MS] [--no-plugin-times]
                             the real-time path on a generated heavy project:
                             block DSP p50/p99/max, deadline misses, CPU and
                             wakeups playing and stopped, heaviest plugins
  nirudaw perf-gate [--frames 128,256] [--mode engine|plain|both] [--jack]
                  [--shield] [--baseline] [--gate FILE] [--json FILE] [--anticipative]
                             the release gate: rtbench and a plain one-thread
                             client at each buffer with a synthetic desktop
                             load beside them, against gate/perf-gate.txt
                             (exit 0 PASS, 1 FAIL, 3 INVALID: real-time limit 0)
  nirudaw pack-check DIR     a layered drum pack (NIRU-DS layered drum pack v1): its
                             pieces, layers and round robins, articulations, kit
                             maps, gaps, rates and channels, names it cannot read
  nirudaw library [--json]   the user library NIRUVAULT keeps the same on every
                             computer (presets, templates, phrases, kits, keys,
                             desk settings) and where it is here
  nirudaw mcp                an MCP server on standard input and output for agent
                             programs (Claude Code, OpenCode, Codex): ASSIST tools
  nirudaw assist models|test NAME|fetch NAME|spend
                             ASSIST model list: what can be used, test a model,
                             fetch a provider list, this month spend
  nirudaw assist ask|recipe ID [--model NAME] [--send] [TEXT]
                             a question or a recipe on the running project: what
                             will be sent, and with --send the answer and cards
  nirudaw assist cards|apply ID|all|skip ID|undo ID|user-mix
                             the running project's ASSIST action cards
  nirudaw ctl CMD...         talk to the running engine: play, stop, toggle,
                             record, stoprecord, retake, locate BEAT, undo, redo,
                             save, status, project, projects, capture, panic,
                             import-midi FILE [BEAT], export-midi,
                             new NAME [TEMPLATE], open DIR, clock MODE,
                             clockport NAME, clockports,
                             bake-drums [dry], unbake-all,
                             store-mix A|B|C [NAME [NOTE]], recall-mix A|B|C,
                             op JSON, send JSON (any message), quit
  nirudaw --version | --help
";

fn main() {
    start_v3();
    nirudaw::engine::topo::leave_shield(); // 1.17 perf gate
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]).to_vec();
    let code = match args.first().map(String::as_str) {
        None => nirudaw::ui::run(&args),
        Some("--engine") => control::run_engine(&rest),
        // 1.5.2 perf-ui
        Some("--bench" | "bench") => cmd_bench(&rest),
        Some("--version" | "-V") => {
            println!("nirudaw {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some("--help" | "-h" | "help") => {
            print!("{HELP}");
            0
        }
        Some("new") => cmd_new(&rest),
        Some("templates") => cmd_templates(), // 1.11.0 proj
        Some("open") => cmd_open(&rest),
        Some("render") => cmd_render(&rest),
        Some("export") => cmd_export(&rest),
        Some("rpp") => cmd_rpp(&rest),
        Some("info") => cmd_info(&rest),
        Some("disk") => cmd_disk(&rest),
        Some("collect") => cmd_collect(&rest),
        Some("archive") => cmd_archive(&rest),
        Some("devices") => cmd_devices(),
        // 1.11.0 quant2
        Some("timing") => nirudaw::timingcli::timing(&rest),
        Some("quantize") => nirudaw::timingcli::quantize(&rest),
        Some("tempo-from") => nirudaw::timingcli::tempo_from(&rest),
        Some("bass-sounds") => nirudaw::bass_sounds::cli(&rest), // 1.12.0 bass sounds
        Some("bass-follow") => nirudaw::bassfollow::cli::run(&rest), // 1.12.0 bass-follow
        Some("trigger") => nirudaw::trigger::cli::run(&rest),    // 1.13.0 trigger
        Some("stems") => nirudaw::stems::cli::run(&rest),        // 1.21 stems
        Some("ctl") => control::ctl(&rest),
        Some("mcp") => nirudaw::assist::mcp::run(&rest),
        Some("assist") => nirudaw::assist::cli::run(&rest), // 1.6.0 core
        Some("loopback-test") => control::loopback::cli(&rest),
        Some("rtbench") => nirudaw::engine::bench::cli(&rest), // 1.15 perf
        Some("perf-gate") => nirudaw::engine::perfgate::cli(&rest), // 1.17 perf gate
        Some("pack-check") => cmd_pack_check(&rest),           // 1.16 drumlayers
        Some("library") => nirudaw::userlib::cli(&rest),       // 1.17 library sync
        Some(a) if a.starts_with('-') => nirudaw::ui::run(&args),
        Some(a) => {
            eprintln!("nirudaw: unknown command {a:?} (see --help)");
            2
        }
    };
    std::process::exit(code);
}

// 1.16 drumlayers
/// `nirudaw pack-check DIR`: what a layered drum pack holds and what is
/// wrong with it (exit 1 when it cannot be played).
fn cmd_pack_check(args: &[String]) -> i32 {
    let Some(dir) = positional(args).first().map(PathBuf::from) else {
        eprintln!("usage: nirudaw pack-check DIR");
        return 2;
    };
    let (text, ok) = nirusample::multi::drumpack::check(&dir);
    print!("{text}");
    if ok {
        0
    } else {
        1
    }
}

// 1.5.2 perf-ui
fn cmd_bench(args: &[String]) -> i32 {
    let dir = positional(args).first().map(PathBuf::from);
    match nirudaw::ui::bench::run(dir.as_deref()) {
        Ok(r) => {
            if args.iter().any(|a| a == "--json") {
                match serde_json::to_string_pretty(&r) {
                    Ok(t) => println!("{t}"),
                    Err(e) => return fail(e),
                }
            } else {
                print!("{}", nirudaw::ui::bench::text(&r));
            }
            0
        }
        Err(e) => fail(e),
    }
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
            skip = matches!(
                a.as_str(),
                "--template"
                    | "--from"
                    | "--to"
                    | "--normalize"
                    | "--audio"
                    | "--dir"
                    | "--artist"
                    | "--gap"
                    // 1.11.0 export
                    | "--range"
                    | "--songs"
                    | "--parts"
                    | "--tail"
                    | "--rate"
                    | "--bundle"
                    | "--ceiling"
                    | "--versions"
            );
            continue;
        }
        v.push(a.as_str());
    }
    v
}

fn cmd_new(args: &[String]) -> i32 {
    let Some(name) = positional(args).first().copied() else {
        return fail(
            "new NAME [--template empty|synth|ensamverk|TEMPLATE] | new NAME --audio FILE [--dir DIR]",
        );
    };
    if let Some(audio) = opt(args, "--audio") {
        let dir = opt(args, "--dir").map(PathBuf::from);
        return match project::create_with_audio(name, dir.as_deref(), Path::new(audio)) {
            Ok((dir, _)) => {
                println!("{}", dir.display());
                0
            }
            Err(e) => fail(e),
        };
    }
    let t = match opt(args, "--template").unwrap_or("empty") {
        "empty" => Template::Empty,
        "synth" => Template::SynthAndAudio,
        "ensamverk" => Template::Ensamverk,
        // 1.11.0 proj: one of the user's project templates.
        other => {
            let Some(t) = nirudaw::projtemplates::find(other) else {
                return fail(format!(
                    "no template {other:?} (empty, synth, ensamverk or one of `nirudaw templates`)"
                ));
            };
            return match project::create_from_template(name, &t) {
                Ok((dir, _)) => {
                    println!("{}", dir.display());
                    0
                }
                Err(e) => fail(e),
            };
        }
    };
    match project::create(name, t) {
        Ok((dir, _)) => {
            println!("{}", dir.display());
            0
        }
        Err(e) => fail(e),
    }
}

// 1.11.0 proj
/// `templates`: the user's project templates, one per line.
fn cmd_templates() -> i32 {
    let list = nirudaw::projtemplates::list();
    if list.is_empty() {
        println!("no project templates yet (PROJECT > SAVE AS TEMPLATE)");
    }
    for t in list {
        println!("{}\t{}", t.name, t.desc);
    }
    0
}

/// `open DIR`: the running engine opens the project, or an engine starts
/// with it; then the DAW's window (not with `--no-ui`).
fn cmd_open(args: &[String]) -> i32 {
    let Some(d) = positional(args).first().copied() else {
        return fail("open DIR [--no-ui]");
    };
    let dir = match std::fs::canonicalize(d) {
        Ok(x) => x,
        Err(e) => return fail(format!("{d}: {e}")),
    };
    if let Err(e) = project::load(&dir, false) {
        return fail(e);
    }
    if control::connect(false).is_ok() {
        let code = control::ctl(&["open".into(), dir.to_string_lossy().into_owned()]);
        if code != 0 {
            return code;
        }
    } else if let Err(e) = control::connect_with(true, Some(&dir)) {
        return fail(e);
    }
    if args.iter().any(|a| a == "--no-ui") {
        println!("{}", dir.display());
        return 0;
    }
    nirudaw::ui::run(&[])
}

fn load(dir: &str) -> Result<(PathBuf, nirudaw::model::Project), String> {
    let d = PathBuf::from(dir);
    project::load(&d, false).map(|p| (d, p))
}

/// 1.5.2 perf-dsp: run the x86-64-v3 build (`nirudaw-v3` next to this
/// program, AVX2) instead of this baseline one when the processor has
/// it (niruaudio::simd). `NIRUAUDIO_SIMD=sse2` keeps the baseline. The
/// v3 build names its process `nirudaw`, so `pgrep -x nirudaw` and the
/// like still find it.
fn start_v3() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with("-v3"))
    {
        // SAFETY: names this thread (the main one, so the process) from
        // a NUL-terminated literal.
        unsafe { libc::prctl(libc::PR_SET_NAME, c"nirudaw".as_ptr()) };
        // A v3 build left from another version goes back to the
        // baseline that started it.
        let want = std::env::var("NIRUDAW_V3_FOR").ok();
        let base = std::env::var_os("NIRUDAW_V3_BASE");
        if let (Some(want), Some(base)) = (want, base) {
            if want != env!("CARGO_PKG_VERSION") {
                use std::os::unix::process::CommandExt;
                let e = std::process::Command::new(&base)
                    .args(std::env::args_os().skip(1))
                    .env("NIRUAUDIO_SIMD", "sse2")
                    .exec();
                eprintln!("nirudaw: the v3 build is not {want}: {e}");
            }
        }
        return;
    }
    let Some(v3) = niruaudio::simd::v3_sibling(&exe) else {
        return;
    };
    use std::os::unix::process::CommandExt;
    let mut args = std::env::args_os();
    let arg0 = args.next().unwrap_or_else(|| exe.clone().into_os_string());
    let e = std::process::Command::new(&v3)
        .arg0(arg0)
        .args(args)
        .env("NIRUDAW_V3_FOR", env!("CARGO_PKG_VERSION"))
        .env("NIRUDAW_V3_BASE", &exe)
        .exec();
    eprintln!(
        "nirudaw: cannot start {}: {e}; the baseline build runs",
        v3.display()
    );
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
    // 1.11.0 export: ranges, tails, 16-bit, rates, bundles, leveling.
    let mut spec = match nirudaw::export::spec_from_args(args, &p) {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    if spec.artist.is_none() {
        spec.artist = Some(nirudaw::devices::Settings::load().artist);
    }
    // 1.19 export: the queue of the project (every recipe, or one).
    let recipe = args
        .iter()
        .position(|a| a == "--recipe")
        .and_then(|i| args.get(i + 1))
        .cloned();
    if has("--queue") || recipe.is_some() {
        let q = nirudaw::release::of(&p).queue;
        let only = match &recipe {
            Some(n) => match q.iter().position(|r| r.name.eq_ignore_ascii_case(n.trim())) {
                Some(i) => Some(i),
                None => return fail(format!("no recipe {n} in the queue")),
            },
            None => None,
        };
        let mut last = -1i32;
        let mut progress = |f: f32| {
            let pc = (f * 100.0) as i32;
            if pc / 10 != last / 10 {
                last = pc;
                eprint!("\rexport {pc:3}%");
            }
        };
        return match nirudaw::export::run_queue(&p, &dir, only, &mut progress) {
            Ok(r) => {
                eprintln!();
                println!("{}", r.message());
                for f in &r.files {
                    println!("{}", f.display());
                }
                if let Some(c) = &r.check {
                    print!("{}", nirudaw::export::check_text(c));
                }
                0
            }
            Err(e) => fail(e),
        };
    }
    eprintln!("{}", nirudaw::release::summary(&p, &spec));
    let mut last = -1i32;
    let mut progress = |f: f32| {
        let pc = (f * 100.0) as i32;
        if pc / 10 != last / 10 {
            last = pc;
            eprint!("\rexport {pc:3}%");
        }
    };
    if has("--check") {
        return match nirudaw::export::check_only(&p, &dir, &spec, &mut progress) {
            Ok(c) => {
                eprintln!();
                print!("{}", nirudaw::export::check_text(&c));
                0
            }
            Err(e) => fail(e),
        };
    }
    match nirudaw::export::export_report(&p, &dir, &spec, &mut progress) {
        Ok(r) => {
            eprintln!();
            println!("{}", r.message());
            for f in &r.files {
                println!("{}", f.display());
            }
            if let Some(c) = &r.check {
                print!("{}", nirudaw::export::check_text(c));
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

// 1.5.0 left: the media tools from the command line.
fn cmd_disk(args: &[String]) -> i32 {
    use nirudaw::taketools::{bytes, size_text};
    let Some(dir) = positional(args).first().copied() else {
        return fail("disk DIR");
    };
    let d = PathBuf::from(dir);
    // Read as it is: an archive stays packed.
    let p: nirudaw::model::Project = match std::fs::read_to_string(d.join("project.json"))
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
    {
        Ok(p) => p,
        Err(e) => return fail(format!("{}: {e}", d.display())),
    };
    let r = nirudaw::mediatools::disk_report(&d, &p, |_| 0);
    println!(
        "{}: {} in all, {} of audio{}",
        p.name,
        size_text(r.total),
        size_text(r.media),
        if r.archive {
            " (an archive, packed)"
        } else {
            ""
        }
    );
    for t in &r.tracks {
        println!(
            "  {:<16} plays {:>10}  other takes {:>10} ({} of {} takes)",
            t.name,
            size_text(t.playing),
            size_text(t.idle),
            t.idle_takes,
            t.takes
        );
    }
    let u = &r.unused;
    println!(
        "  not used: free {}, only undo {}, only autosaves {}, your versions keep {}",
        size_text(bytes(&u.free)),
        size_text(bytes(&u.undo)),
        size_text(bytes(&u.versions)),
        size_text(bytes(&u.saved))
    );
    println!(
        "  versions: {} saved ({}), {} autosave ({})",
        r.saved_versions.0,
        size_text(r.saved_versions.1),
        r.auto_versions.0,
        size_text(r.auto_versions.1)
    );
    for (what, b) in &r.other {
        println!("  {what}: {}", size_text(*b));
    }
    for o in &r.outside {
        println!(
            "  outside: {} ({}, {} on {}){}",
            o.path,
            size_text(o.bytes),
            o.plugin,
            o.track,
            if o.missing { " missing" } else { "" }
        );
    }
    0
}

fn cmd_collect(args: &[String]) -> i32 {
    let Some(dir) = positional(args).first().copied() else {
        return fail("collect DIR");
    };
    let (dir, mut p) = match load(dir) {
        Ok(x) => x,
        Err(e) => return fail(e),
    };
    let c = match nirudaw::mediatools::collect(&dir, &p) {
        Ok(c) => c,
        Err(e) => return fail(e),
    };
    for op in &c.ops {
        if let Err(e) = nirudaw::ops::apply(&mut p, op) {
            return fail(e);
        }
    }
    if !c.ops.is_empty() {
        if let Err(e) = project::save(&dir, &p) {
            return fail(e);
        }
    }
    println!(
        "collected {} files ({}), {} names pointed at their copies",
        c.copied,
        nirudaw::taketools::size_text(c.bytes),
        c.relinked
    );
    0
}

fn cmd_archive(args: &[String]) -> i32 {
    let pos = positional(args);
    let Some(dir) = pos.first().copied() else {
        return fail("archive DIR [OUT]");
    };
    let (dir, p) = match load(dir) {
        Ok(x) => x,
        Err(e) => return fail(e),
    };
    let to = pos
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| nirudaw::mediatools::archive_dir(&p));
    match nirudaw::mediatools::archive(&dir, &p, &to, &mut |_| {}) {
        Ok(i) => {
            println!("{}", to.display());
            eprintln!(
                "nirudaw: {} of audio in {} ({} FLAC, {} WAV)",
                nirudaw::taketools::size_text(i.wav_bytes),
                nirudaw::taketools::size_text(i.stored_bytes),
                i.files.iter().filter(|f| f.bits > 0).count(),
                i.files.iter().filter(|f| f.bits == 0).count()
            );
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

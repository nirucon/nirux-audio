//! `xtask gate`: the audio quality gate over every built plugin.
//!
//!   xtask gate DIST [PLUGIN...] [--bless] [--quick] [--jobs N] [--out DIR]
//!
//! Per plugin, in parallel: audiogate (signals through the CLAP build at
//! every rate and block size, silence, latency, automation clicks, state
//! and presets against gate/, fuzzing, real-time safety, CPU), then the
//! external validators found on PATH: clap-validator, pluginval (VST3)
//! and sord_validate plus lv2info (LV2). Each run gets its own empty
//! HOME, so nothing touches the user's presets or files. Writes
//! OUT/report.md and exits non-zero on any failure.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Default, Clone)]
struct Finding {
    check: String,
    level: String,
    detail: String,
}

#[derive(Default, Clone)]
struct Outcome {
    slug: String,
    findings: Vec<Finding>,
}

impl Outcome {
    fn add(&mut self, check: &str, level: &str, detail: impl Into<String>) {
        self.findings.push(Finding {
            check: check.into(),
            level: level.into(),
            detail: detail.into(),
        });
    }
    fn count(&self, level: &str) -> usize {
        self.findings.iter().filter(|f| f.level == level).count()
    }
}

fn which(tool: &str) -> Option<PathBuf> {
    let env = format!("AUDIOGATE_{}", tool.to_uppercase().replace('-', "_"));
    if let Some(p) = std::env::var_os(env) {
        return Some(PathBuf::from(p));
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(tool))
            .find(|p| p.is_file())
    })
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            for d in it.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn tail(s: &str, lines: usize) -> String {
    let v: Vec<&str> = s.lines().collect();
    v[v.len().saturating_sub(lines)..].join(" | ")
}

fn home_env(cmd: &mut Command, home: &Path) {
    let _ = std::fs::create_dir_all(home);
    cmd.env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env_remove("DISPLAY");
}

fn run_audiogate(
    bin: &Path,
    dist: &Path,
    slug: &str,
    gate: &Path,
    out: &Path,
    extra: &[String],
    o: &mut Outcome,
) {
    let clap = dist.join(format!("{}.clap", slug.to_uppercase()));
    let mut cmd = Command::new("timeout");
    cmd.arg("3600")
        .arg(bin)
        .arg(&clap)
        .arg(slug)
        .arg(gate)
        .arg(out)
        .args(extra);
    home_env(&mut cmd, &out.join("home").join(slug));
    let res = cmd.stderr(Stdio::piped()).stdout(Stdio::piped()).output();
    let Ok(res) = res else {
        o.add("audiogate", "FAIL", "could not start audiogate");
        return;
    };
    let stdout = String::from_utf8_lossy(&res.stdout);
    let mut last_phase = String::new();
    let mut done = false;
    for line in stdout.lines() {
        let f: Vec<&str> = line.splitn(4, '\t').collect();
        match f.first() {
            Some(&"RESULT") if f.len() == 4 => o.add(f[1], f[2], f[3]),
            Some(&"PHASE") if f.len() >= 2 => last_phase = f[1].to_string(),
            Some(&"DONE") => done = true,
            _ => {}
        }
    }
    if !done {
        let err = String::from_utf8_lossy(&res.stderr);
        o.add(
            "crash",
            "FAIL",
            format!(
                "audiogate died ({}) during \"{last_phase}\": {}",
                res.status,
                tail(&err, 6)
            ),
        );
    }
}

fn run_clap_validator(tool: &Path, dist: &Path, slug: &str, out: &Path, o: &mut Outcome) {
    let clap = dist.join(format!("{}.clap", slug.to_uppercase()));
    let mut cmd = Command::new(tool);
    cmd.args(["validate", "--only-failed"]).arg(&clap);
    home_env(&mut cmd, &out.join("home").join(format!("{slug}-cv")));
    match cmd.output() {
        Ok(r) => {
            let text = strip_ansi(&String::from_utf8_lossy(&r.stdout));
            let summary = text
                .lines()
                .find(|l| l.contains("tests run"))
                .unwrap_or("")
                .trim()
                .to_string();
            if summary.contains(" 0 failed") {
                o.add("clap-validator", "PASS", summary);
            } else {
                let fails: Vec<&str> = text
                    .lines()
                    .filter(|l| l.contains("FAILED") || l.contains("failed:"))
                    .take(6)
                    .collect();
                o.add(
                    "clap-validator",
                    "FAIL",
                    format!("{summary} {}", fails.join(" | ")),
                );
            }
        }
        Err(e) => o.add("clap-validator", "FAIL", format!("could not run: {e}")),
    }
}

fn run_pluginval(tool: &Path, dist: &Path, slug: &str, name: &str, out: &Path, o: &mut Outcome) {
    let vst3 = dist.join(format!("{name}.vst3"));
    let mut cmd = Command::new("timeout");
    let logs = out.join(format!("{slug}-pluginval"));
    cmd.arg("1800")
        .arg(tool)
        .args([
            "validate",
            "--strictness-level",
            "10",
            "--skip-gui-tests",
            // pluginval's watchdog: a test with no word for 30 s (its
            // default) fails. A shared CI runner gating every plugin at
            // once took longer on NIRUSAMPLE at 192 kHz with 16-sample
            // blocks; real-time safety is the gate's own realtime and cpu
            // checks, not this.
            "--timeout-ms",
            "180000",
            "--sample-rates",
            "44100,48000,96000,192000",
            "--block-sizes",
            "16,64,333,1024,4096",
            "--output-dir",
        ])
        .arg(&logs)
        .arg(&vst3);
    home_env(&mut cmd, &out.join("home").join(format!("{slug}-pv")));
    // JUCE opens an X display even without GUI tests: only ever a private
    // one (AUDIOGATE_DISPLAY), never the desktop's.
    match std::env::var_os("AUDIOGATE_DISPLAY") {
        Some(d) => {
            cmd.env("DISPLAY", d);
        }
        None => {
            cmd.env("DISPLAY", ":nonexistent");
        }
    }
    match cmd.output() {
        Ok(r) => {
            let text = String::from_utf8_lossy(&r.stdout).into_owned()
                + &String::from_utf8_lossy(&r.stderr);
            let _ = std::fs::write(out.join(format!("{slug}.pluginval.log")), &text);
            if r.status.success() {
                o.add("pluginval", "PASS", "VST3, strictness 10");
            } else {
                let fails: Vec<&str> = text
                    .lines()
                    .filter(|l| {
                        l.contains("!!!") || l.contains("FAILED") || l.contains("*** FAILED")
                    })
                    .take(6)
                    .collect();
                o.add(
                    "pluginval",
                    "FAIL",
                    format!("{} {}", r.status, fails.join(" | ")),
                );
            }
        }
        Err(e) => o.add("pluginval", "FAIL", format!("could not run: {e}")),
    }
}

fn run_lv2(dist: &Path, slug: &str, name: &str, o: &mut Outcome) {
    let bundle = dist.join(format!("{name}.lv2"));
    if !bundle.is_dir() {
        return;
    }
    let ttls: Vec<PathBuf> = std::fs::read_dir(&bundle)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "ttl"))
                .collect()
        })
        .unwrap_or_default();
    if let Some(sv) = which("sord_validate") {
        // The LV2 specification's own schema files, from the system.
        let spec_dir = [
            "/usr/lib/lv2",
            "/usr/lib/x86_64-linux-gnu/lv2",
            "/usr/local/lib/lv2",
        ]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.join("core.lv2").is_dir());
        if let Some(spec) = spec_dir {
            let mut spec_ttls = Vec::new();
            if let Ok(d) = std::fs::read_dir(&spec) {
                for e in d.flatten() {
                    if let Ok(dd) = std::fs::read_dir(e.path()) {
                        spec_ttls.extend(
                            dd.flatten()
                                .map(|f| f.path())
                                .filter(|p| p.extension().is_some_and(|x| x == "ttl")),
                        );
                    }
                }
            }
            // The system's specification files have errors of their own:
            // only what our files add counts.
            let lines = |extra: &[PathBuf]| -> Option<std::collections::BTreeMap<String, usize>> {
                let r = Command::new(&sv)
                    .args(&spec_ttls)
                    .args(extra)
                    .output()
                    .ok()?;
                let text = String::from_utf8_lossy(&r.stdout).into_owned()
                    + &String::from_utf8_lossy(&r.stderr);
                let mut m = std::collections::BTreeMap::new();
                for l in text.lines().filter(|l| l.starts_with("error")) {
                    *m.entry(l.to_string()).or_insert(0) += 1;
                }
                Some(m)
            };
            match (lines(&[]), lines(&ttls)) {
                (Some(base), Some(with)) => {
                    let errs: Vec<String> = with
                        .iter()
                        .filter(|(l, n)| base.get(*l).copied().unwrap_or(0) < **n)
                        .map(|(l, _)| l.clone())
                        .take(6)
                        .collect();
                    if errs.is_empty() {
                        o.add(
                            "lv2-validate",
                            "PASS",
                            format!("{} files against the LV2 schema", ttls.len()),
                        );
                    } else {
                        o.add("lv2-validate", "FAIL", errs.join(" | "));
                    }
                }
                _ => o.add("lv2-validate", "FAIL", "could not run sord_validate"),
            }
        } else {
            o.add(
                "lv2-validate",
                "INFO",
                "skipped: no LV2 specification installed",
            );
        }
    } else {
        o.add("lv2-validate", "INFO", "skipped: sord_validate not on PATH");
    }
    if let Some(info) = which("lv2info") {
        let uri = format!("https://github.com/nirucon/nirux-audio/{slug}");
        let r = Command::new(info).arg(&uri).env("LV2_PATH", dist).output();
        match r {
            Ok(r) if r.status.success() && String::from_utf8_lossy(&r.stdout).contains(name) => {
                o.add("lv2info", "PASS", "lilv loads the bundle")
            }
            Ok(r) => o.add(
                "lv2info",
                "FAIL",
                tail(&String::from_utf8_lossy(&r.stderr), 3),
            ),
            Err(e) => o.add("lv2info", "FAIL", format!("could not run: {e}")),
        }
    }
}

pub fn run(
    root: &Path,
    plugins: &[&str],
    args: &[String],
    describe: impl Fn(&Path) -> (String, bool),
) {
    let dist = PathBuf::from(&args[0]);
    let mut only: Vec<String> = Vec::new();
    let mut extra: Vec<String> = Vec::new();
    let mut jobs = std::thread::available_parallelism()
        .map(|n| n.get() / 2)
        .unwrap_or(2)
        .max(1);
    let mut out = root.join("target/gate");
    let mut it = args[1..].iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--bless" | "--quick" => extra.push(a.clone()),
            "--jobs" => jobs = it.next().and_then(|v| v.parse().ok()).unwrap_or(jobs),
            "--out" => out = it.next().map(PathBuf::from).unwrap_or(out),
            s => only.push(s.to_string()),
        }
    }
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .current_dir(root)
        .args([
            "build",
            "--release",
            "--locked",
            "-p",
            "xtask",
            "--bin",
            "audiogate",
        ])
        .status()
        .expect("cargo");
    assert!(status.success(), "building audiogate failed");
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let bin = target.join("release/audiogate");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let gate = root.join("gate");
    let cv = which("clap-validator");
    let pv = which("pluginval");
    let mut todo: Vec<(String, String, bool)> = Vec::new();
    for slug in plugins {
        if !only.is_empty() && !only.iter().any(|o| o == slug) {
            continue;
        }
        let clap = dist.join(format!("{}.clap", slug.to_uppercase()));
        if !clap.exists() {
            eprintln!(
                "{} is missing: build with `xtask bundle` first",
                clap.display()
            );
            std::process::exit(2);
        }
        let (name, lv2) = describe(&clap);
        todo.push((slug.to_string(), name, lv2));
    }
    println!(
        "gate: {} plugins, {jobs} at a time; clap-validator {}, pluginval {}",
        todo.len(),
        if cv.is_some() { "yes" } else { "not found" },
        if pv.is_some() { "yes" } else { "not found" }
    );
    let queue = Arc::new(Mutex::new(todo));
    let results = Arc::new(Mutex::new(Vec::<Outcome>::new()));
    let mut handles = Vec::new();
    for _ in 0..jobs {
        let (queue, results) = (queue.clone(), results.clone());
        let (bin, dist, gate, out, extra) = (
            bin.clone(),
            dist.clone(),
            gate.clone(),
            out.clone(),
            extra.clone(),
        );
        let (cv, pv) = (cv.clone(), pv.clone());
        handles.push(std::thread::spawn(move || loop {
            let Some((slug, name, lv2)) = queue.lock().unwrap().pop() else {
                break;
            };
            let mut o = Outcome {
                slug: slug.clone(),
                ..Default::default()
            };
            run_audiogate(&bin, &dist, &slug, &gate, &out, &extra, &mut o);
            if let Some(cv) = &cv {
                run_clap_validator(cv, &dist, &slug, &out, &mut o);
            }
            if let Some(pv) = &pv {
                run_pluginval(pv, &dist, &slug, &name, &out, &mut o);
            }
            if lv2 {
                run_lv2(&dist, &slug, &name, &mut o);
            }
            let (f, w) = (o.count("FAIL"), o.count("WARN"));
            println!(
                "{:<16} {}",
                slug,
                if f > 0 {
                    format!("FAIL ({f})")
                } else if w > 0 {
                    format!("warn ({w})")
                } else {
                    "ok".into()
                }
            );
            results.lock().unwrap().push(o);
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    let mut results = results.lock().unwrap().clone();
    results.sort_by(|a, b| a.slug.cmp(&b.slug));
    let mut md = String::from("# Audio quality gate\n\n| Plugin | Fail | Warn | CPU (here, default / heaviest preset) |\n| --- | --- | --- | --- |\n");
    let mut fails = 0;
    for o in &results {
        let cpu = o
            .findings
            .iter()
            .find(|f| f.check == "cpu")
            .map(|f| f.detail.clone())
            .unwrap_or_default();
        md += &format!(
            "| {} | {} | {} | {} |\n",
            o.slug,
            o.count("FAIL"),
            o.count("WARN"),
            cpu
        );
        fails += o.count("FAIL");
    }
    md += "\n## Findings\n";
    for o in &results {
        md += &format!("\n### {}\n\n", o.slug);
        for f in &o.findings {
            md += &format!("- {} **{}**: {}\n", f.level, f.check, f.detail);
        }
    }
    std::fs::write(out.join("report.md"), &md).unwrap();
    println!("\nreport: {}", out.join("report.md").display());
    for o in &results {
        for f in o
            .findings
            .iter()
            .filter(|f| f.level == "FAIL" || f.level == "WARN")
        {
            println!("{:<16} {} {}: {}", o.slug, f.level, f.check, f.detail);
        }
    }
    if fails > 0 {
        println!("\ngate: {fails} failures");
        std::process::exit(1);
    }
    println!("\ngate passed");
}

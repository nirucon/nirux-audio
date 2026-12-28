//! Batch mode for loose files, no window:
//!
//! `nirumasterlab --batch DIR --style NAME --target Dynamic|Balanced|Loud
//! --bundle NAME [--out DIR] [--fix-spots]`
//!
//! Every audio file in DIR (not below it) is mastered on its own, as the
//! quick start's MASTER ALBUM would: the style's preset with the moves
//! the mix suggests (`suggest::suggest_for`), at the target word, each
//! song even on the target, and rendered to the bundle's deliverables by
//! the same render as `--render`. Each file gets its own folder with the
//! render's reports and Summary.txt under OUT (default DIR/Masters), and
//! OUT/Batch summary.txt lists every file. The exit code is 0 when every
//! file rendered without a FIX, 1 when one failed or has one, 2 for a
//! wrong command line. With `--fix-spots` the problem spots each mix has
//! get their suggested fixes first, only where they are (0.60); the
//! reports list the spots and the fixes made either way.
use crate::lab::app::clean_title;
use crate::lab::easy_ops::audio_in;
use nirumasterlab_core::checks::Level;
use nirumasterlab_core::easy::{self, Bundle, Target, STYLES};
use nirumasterlab_core::params::*;
use nirumasterlab_core::project::{Project, Track};
use std::path::{Path, PathBuf};

pub const USAGE: &str = "nirumasterlab --batch DIR --style NAME --target Dynamic|Balanced|Loud --bundle NAME [--out DIR] [--fix-spots]

Masters every audio file in DIR on its own (no window): the style's preset
with the moves the mix suggests, at the target, rendered to the bundle's
deliverables. Each file gets a folder with its reports under OUT (default:
DIR/Masters); OUT/Batch summary.txt lists them all. The reports list each
mix's problem spots with their times; --fix-spots fixes them first, only
where they are. Exit code 0: every file done without a FIX; 1: a file failed
or needs a fix; 2: a wrong command line.";

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub dir: PathBuf,
    pub style: usize,
    pub target: Target,
    pub bundle: Bundle,
    pub out: PathBuf,
    /// Fix the problem spots first (0.60).
    pub fix_spots: bool,
}

/// The styles and bundles in words, for the help and the errors.
fn choices() -> String {
    let styles: Vec<&str> = easy::listed().into_iter().map(|i| STYLES[i].name).collect();
    let bundles: Vec<String> = Bundle::ALL
        .iter()
        .map(|b| format!("{} ({})", b.key(), b.name()))
        .collect();
    format!(
        "Styles: {}.\nBundles: {}.",
        styles.join(", "),
        bundles.join(", ")
    )
}

/// The full help text.
pub fn help() -> String {
    format!("{USAGE}\n\n{}", choices())
}

/// A bundle by its key or its name ("lp12", "12-inch LP").
pub fn bundle_of(s: &str) -> Option<Bundle> {
    Bundle::parse(&s.to_lowercase()).or_else(|| {
        Bundle::ALL
            .into_iter()
            .find(|b| b.name().eq_ignore_ascii_case(s.trim()))
    })
}

/// Read the arguments after `--batch`.
pub fn parse(args: &[String]) -> Result<Job, String> {
    let mut dir: Option<PathBuf> = None;
    let (mut style, mut target, mut bundle, mut out) = (None, None, None, None);
    let mut fix_spots = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |what: &str| -> Result<String, String> {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{a} needs {what}"))
        };
        match a.as_str() {
            "--style" => {
                let v = val("a style")?;
                style = Some(easy::style_index(&v).ok_or_else(|| format!("no style \"{v}\""))?);
            }
            "--target" => {
                let v = val("Dynamic, Balanced or Loud")?;
                target = Some(
                    Target::parse(&v)
                        .ok_or_else(|| format!("no target \"{v}\" (Dynamic, Balanced or Loud)"))?,
                );
            }
            "--bundle" => {
                let v = val("a bundle")?;
                bundle = Some(bundle_of(&v).ok_or_else(|| format!("no bundle \"{v}\""))?);
            }
            "--out" => out = Some(PathBuf::from(val("a folder")?)),
            "--fix-spots" => fix_spots = true,
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            s if dir.is_none() => dir = Some(PathBuf::from(s)),
            s => return Err(format!("one folder only (also got {s})")),
        }
    }
    let dir = dir.ok_or("the folder of mixes is missing")?;
    if !dir.is_dir() {
        return Err(format!("{} is not a folder", dir.display()));
    }
    let style = style.ok_or("--style is missing")?;
    Ok(Job {
        out: out.unwrap_or_else(|| dir.join("Masters")),
        dir,
        style,
        target: target.unwrap_or(STYLES[style].default),
        bundle: bundle.ok_or("--bundle is missing")?,
        fix_spots,
    })
}

/// The project that masters one file: one song, the style's preset at
/// the target (with the mix's moves when it could be measured).
pub fn project_for(file: &Path, job: &Job) -> Project {
    let s = &STYLES[job.style];
    let preset = nirumasterlab_core::presets::factory()
        .into_iter()
        .find(|p| p.name == s.preset);
    let mut values = preset.map(|p| p.values).unwrap_or_else(defaults);
    if let Ok(d) = nirumasterlab_core::decode::decode_file(file) {
        let l = &d.channels[0];
        let r = d.channels.get(1).unwrap_or(l);
        let a = nirumasterlab_core::analysis::analyze(l, r, d.rate);
        let f = nirumasterlab_core::suggest::features(&a);
        values =
            nirumasterlab_core::suggest::suggest_for(&f, job.style, &values, job.target).values;
    }
    values[LOUDNESS] = PARAMS[LOUDNESS].sanitize(s.lufs_of(job.target));
    // One song: even on the target.
    values[LEVEL_MATCH] = 0.0;
    let stem = file
        .file_stem()
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_default();
    let title = clean_title(&stem);
    let mut p = Project::default();
    p.album.title = title.clone();
    p.tracks.push(Track {
        file: file.to_string_lossy().to_string(),
        title,
        ..Default::default()
    });
    job.bundle.apply(&mut p.deliver);
    p.deliver.folder = job.out.to_string_lossy().to_string();
    p.master = values;
    p.preset = s.preset.to_string();
    p.style = s.category.to_string();
    p
}

/// One file's result: its name, the folder made, the verdict per
/// deliverable, or the error.
#[derive(Clone, Debug)]
pub struct Done {
    pub file: String,
    pub folder: Option<PathBuf>,
    pub verdicts: Vec<(String, Level)>,
    pub error: Option<String>,
    /// Problem spots fixed (`--fix-spots`).
    pub fixed: usize,
}

impl Done {
    pub fn failed(&self) -> bool {
        self.error.is_some() || self.verdicts.iter().any(|v| v.1 == Level::Fail)
    }

    fn line(&self) -> String {
        match &self.error {
            Some(e) => format!("FAILED  {}: {e}", self.file),
            None => {
                let v: Vec<String> = self
                    .verdicts
                    .iter()
                    .map(|(k, l)| format!("{k} {}", word(*l)))
                    .collect();
                let head = if self.failed() { "FIX" } else { "OK" };
                let fixed = match self.fixed {
                    0 => String::new(),
                    1 => ", 1 place fixed".into(),
                    n => format!(", {n} places fixed"),
                };
                format!("{head:<7} {}: {}{fixed}", self.file, v.join(", "))
            }
        }
    }
}

/// The app's words for a check's level (as on the Ready page).
fn word(l: Level) -> &'static str {
    match l {
        Level::Pass | Level::Info => "OK",
        Level::Warn => "CHECK",
        Level::Fail => "FIX",
    }
}

/// Master every file of the job; the summary is written and printed.
pub fn run(job: &Job) -> Vec<Done> {
    let files = audio_in(&job.dir);
    let mut out = Vec::new();
    let _ = std::fs::create_dir_all(&job.out);
    let s = &STYLES[job.style];
    eprintln!(
        "{} files, {} at {} ({:.1} LUFS), {}",
        files.len(),
        s.name,
        job.target.name(),
        s.lufs_of(job.target),
        job.bundle.name()
    );
    for (i, f) in files.iter().enumerate() {
        let name = f
            .file_name()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_default();
        eprintln!("[{}/{}] {name}", i + 1, files.len());
        let mut p = project_for(f, job);
        let mut fixed = 0;
        if job.fix_spots {
            match nirumasterlab_core::spots::fix_project(&mut p) {
                Ok(v) => {
                    for (_, x) in &v {
                        eprintln!("        spot fix: {}", x.line());
                    }
                    fixed = v.len();
                }
                Err(e) => eprintln!("        no spot fixes: {e}"),
            }
        }
        let prog = nirumasterlab_core::render::Progress::default();
        let d = match nirumasterlab_core::render::render(&p, &prog) {
            Ok(o) => Done {
                file: name,
                folder: Some(o.folder.clone()),
                verdicts: o
                    .reports
                    .iter()
                    .map(|r| (r.kind.clone(), r.verdict()))
                    .collect(),
                error: None,
                fixed,
            },
            Err(e) => Done {
                file: name,
                folder: None,
                verdicts: Vec::new(),
                error: Some(e),
                fixed,
            },
        };
        println!("{}", d.line());
        out.push(d);
    }
    let failed = out.iter().filter(|d| d.failed()).count();
    let mut text = format!(
        "NIRUMASTERLAB batch, {}\nStyle {}, {} ({:.1} LUFS), {}\nFrom {}\n\n",
        nirumasterlab_core::render::now_local().0,
        s.name,
        job.target.name(),
        s.lufs_of(job.target),
        job.bundle.name(),
        job.dir.display()
    );
    for d in &out {
        text.push_str(&d.line());
        text.push('\n');
        if let Some(f) = &d.folder {
            text.push_str(&format!("        {}\n", f.display()));
        }
    }
    text.push_str(&format!(
        "\n{} files, {} done, {} failed or with a FIX\n",
        out.len(),
        out.len() - failed,
        failed
    ));
    let _ = std::fs::write(job.out.join("Batch summary.txt"), &text);
    println!(
        "{} files, {} failed or with a FIX. {}",
        out.len(),
        failed,
        job.out.join("Batch summary.txt").display()
    );
    out
}

/// `--batch ...`: the exit code.
pub fn cli(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", help());
        return 0;
    }
    let job = match parse(args) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("{e}\n\n{}", help());
            return 2;
        }
    };
    let done = run(&job);
    if done.is_empty() {
        eprintln!("no audio files in {}", job.dir.display());
        return 1;
    }
    i32::from(done.iter().any(Done::failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_command_line() {
        let dir = std::env::temp_dir();
        let d = dir.to_string_lossy().to_string();
        let j = parse(&args(&[
            &d,
            "--style",
            "black metal",
            "--target",
            "loud",
            "--bundle",
            "lp12",
        ]))
        .unwrap();
        assert_eq!(STYLES[j.style].name, "Black Metal");
        assert_eq!(j.target, Target::Loud);
        assert_eq!(j.bundle, Bundle::Lp12);
        assert_eq!(j.out, dir.join("Masters"));
        let j = parse(&args(&[
            &d,
            "--style",
            "Rock",
            "--bundle",
            "Spotify / Apple",
            "--out",
            "/x/y",
        ]))
        .unwrap();
        assert_eq!(j.target, STYLES[j.style].default);
        assert_eq!(j.bundle, Bundle::SpotifyApple);
        assert_eq!(j.out, PathBuf::from("/x/y"));
        for bad in [
            vec![d.as_str(), "--style", "polka", "--bundle", "lp12"],
            vec![d.as_str(), "--style", "Doom"],
            vec![
                d.as_str(),
                "--style",
                "Doom",
                "--bundle",
                "lp12",
                "--target",
                "huge",
            ],
            vec!["/no/such/dir", "--style", "Doom", "--bundle", "lp12"],
            vec![d.as_str(), "--bundle", "lp12"],
            vec![d.as_str(), "--style"],
            vec![d.as_str(), "--frobnicate"],
        ] {
            assert!(parse(&args(&bad)).is_err(), "{bad:?}");
        }
        assert_eq!(cli(&args(&["--style", "Doom"])), 2);
        assert_eq!(cli(&args(&["--help"])), 0);
        let h = help();
        assert!(
            h.contains("--batch DIR")
                && h.contains("Jazz and Classical")
                && h.contains("lp12")
                && h.contains("--fix-spots")
        );
    }

    /// Generated mixes and one broken file through the whole batch: a
    /// folder with reports per good file, the summary, exit code 1.
    #[test]
    fn a_batch_of_generated_mixes() {
        let dir = std::env::temp_dir().join(format!("nmlab-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (i, name) in ["01 First Song.wav", "02 Second Song.wav"]
            .iter()
            .enumerate()
        {
            let (l, r) = nirumasterlab_core::presets::test_mix(44100.0, 5.0 + i as f32);
            nirumasterlab_core::wav::write_file(
                &dir.join(name),
                44100,
                &[&l, &r],
                nirumasterlab_core::wav::SampleFormat::Int24,
                &Default::default(),
            )
            .unwrap();
        }
        let out = dir.join("Out");
        let a = |extra: &[&str]| {
            let mut v = args(&[
                &dir.to_string_lossy(),
                "--style",
                "Rock",
                "--target",
                "Balanced",
                "--bundle",
                "lp12",
                "--out",
                &out.to_string_lossy(),
            ]);
            v.extend(args(extra));
            v
        };
        assert_eq!(cli(&a(&[])), 0, "two good mixes");
        for t in ["First Song", "Second Song"] {
            let f = out.join(t);
            assert!(f.join("Summary.txt").exists(), "{t}: no summary");
            assert!(f.join("Vinyl").is_dir(), "{t}: no vinyl folder");
        }
        let sum = std::fs::read_to_string(out.join("Batch summary.txt")).unwrap();
        assert!(
            sum.contains("01 First Song.wav") && sum.contains("2 files, 2 done"),
            "{sum}"
        );
        // A broken file fails the batch, the others are still made.
        std::fs::write(dir.join("03 Broken.wav"), b"RIFF not really").unwrap();
        assert_eq!(cli(&a(&[])), 1);
        let sum = std::fs::read_to_string(out.join("Batch summary.txt")).unwrap();
        assert!(sum.contains("FAILED  03 Broken.wav"), "{sum}");
        assert!(sum.contains("3 files, 2 done, 1 failed"), "{sum}");
        // The master is the style's preset at the target.
        let p = project_for(&dir.join("01 First Song.wav"), &parse(&a(&[])).unwrap());
        assert_eq!(p.preset, "Rock Arena");
        assert_eq!(p.master[LOUDNESS], -10.5);
        assert_eq!(p.tracks.len(), 1);
        assert_eq!(p.album.title, "First Song");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 0.60: `--fix-spots` fixes a mix's problem spots before the render,
    /// and the report lists them with their times.
    #[test]
    fn a_batch_fixes_problem_spots() {
        let dir = std::env::temp_dir().join(format!("nmlab-batch-spots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Out of phase from 4 to 7 s.
        let (mut l, mut r) = nirumasterlab_core::presets::test_mix(44100.0, 12.0);
        for i in 4 * 44100..7 * 44100 {
            let v = 0.3 * (i as f32 * 0.07).sin() * (i as f32 * 0.0013).sin();
            l[i] += v;
            r[i] -= v;
        }
        nirumasterlab_core::wav::write_file(
            &dir.join("01 Phase.wav"),
            44100,
            &[&l, &r],
            nirumasterlab_core::wav::SampleFormat::Int24,
            &Default::default(),
        )
        .unwrap();
        let out = dir.join("Out");
        let a = |extra: &[&str]| {
            let mut v = args(&[
                &dir.to_string_lossy(),
                "--style",
                "Doom",
                "--bundle",
                "streaming",
                "--out",
                &out.to_string_lossy(),
            ]);
            v.extend(args(extra));
            v
        };
        assert!(!parse(&a(&[])).unwrap().fix_spots);
        assert!(parse(&a(&["--fix-spots"])).unwrap().fix_spots);
        let done = run(&parse(&a(&["--fix-spots"])).unwrap());
        assert_eq!(done.len(), 1);
        assert!(done[0].fixed >= 1, "{done:?}");
        let sum = std::fs::read_to_string(out.join("Batch summary.txt")).unwrap();
        assert!(sum.contains("place"), "{sum}");
        let folder = done[0].folder.clone().unwrap();
        let rep = std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.path().join("Report.txt"))
            .find(|p| p.exists())
            .unwrap();
        let text = std::fs::read_to_string(rep).unwrap();
        assert!(text.contains("PROBLEM SPOTS (IN THE MIXES)"), "{text}");
        assert!(text.contains("0:04"), "{text}");
        assert!(text.contains("Fix made: "), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

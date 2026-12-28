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
//!
//! 0.60: `--album [TITLE]` makes the files one album instead (see
//! [`album_project`]): in name order or the order of `--order FILE`, one
//! master for the record (the same style, target and character, one
//! level across it), vinyl and tape sides per file or by length, songs
//! inside a file from `--markers FILE`, titles from `--titles FILE`, and
//! `--artist`, `--year` and `--genre` for the tags (also without
//! `--album`).
use crate::lab::app::{clean_title, parse_number};
use crate::lab::easy_ops::audio_in;
use nirumasterlab_core::checks::Level;
use nirumasterlab_core::easy::{self, Bundle, Target, STYLES};
use nirumasterlab_core::params::*;
use nirumasterlab_core::project::{Project, Track};
use std::path::{Path, PathBuf};

pub const USAGE: &str = "nirumasterlab --batch DIR --style NAME --target Dynamic|Balanced|Loud --bundle NAME[,NAME...] [--out DIR] [--fix-spots]
       [--artist NAME] [--year YYYY] [--genre NAME]
       [--album [TITLE] [--order FILE] [--markers FILE] [--titles FILE]
                [--sides auto|files] [--between even|album]]

Masters every audio file in DIR on its own (no window): the style's preset
with the moves the mix suggests, at the target, rendered to the bundle's
deliverables (more bundles: lp12,c60,bandcamp). Each file gets a folder with
its reports under OUT (default: DIR/Masters); OUT/Batch summary.txt lists them all. Exit code 0: every file
done without a FIX; 1: a file failed or needs a fix; 2: a wrong command line.
The reports list each mix's problem spots with their times; --fix-spots fixes
them first, only where they are.

--album makes the files one album (TITLE, else the folder's name): in name
order, or the order of --order FILE (a file name a line), mastered as one
record (one style, target and level across it). Vinyl and tape sides:
--sides auto (default: by length, a file never cut) or files (side A, B, ...
a file each). --markers FILE splits files into songs: lines of
\"file, time, title\" (time 1:42.477 or seconds; time 0 names the file's
first song), or TOML [[marker]] tables with file, time and title. --titles
FILE: a song title a line, in album order. --between: even (every song on
the target) or album (the album's dynamics kept); default: the style's.
Names are written in plain ASCII (\"Cachtice\"), the tags in full.";

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub dir: PathBuf,
    pub style: usize,
    pub target: Target,
    pub bundle: Bundle,
    /// More bundles (0.60: `--bundle bandcamp,lp12,c60`): every
    /// deliverable of each.
    pub more: Vec<Bundle>,
    pub out: PathBuf,
    /// Fix the problem spots first (0.60).
    pub fix_spots: bool,
    /// The tags for every file (empty: not set).
    pub artist: String,
    pub year: String,
    pub genre: String,
    /// One album instead of a master per file (0.60).
    pub album: Option<AlbumJob>,
}

/// What `--album` asks for (0.60).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlbumJob {
    /// The album's title (empty: the folder's name).
    pub title: String,
    pub order: Option<PathBuf>,
    pub markers: Option<PathBuf>,
    pub titles: Option<PathBuf>,
    /// Vinyl and tape sides: a side per file (else by length).
    pub side_per_file: bool,
    /// Between songs: keep the album's dynamics (Some(true)), even
    /// (Some(false)), or the style's default.
    pub album_dynamics: Option<bool>,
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
    let (mut style, mut target, mut out) = (None, None, None);
    let (mut artist, mut year, mut genre) = (String::new(), String::new(), String::new());
    let mut album: Option<AlbumJob> = None;
    let mut bundles: Vec<Bundle> = Vec::new();
    let mut album_opts = AlbumJob::default();
    let mut album_only: Vec<&str> = Vec::new();
    let mut fix_spots = false;
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        if a == "--album" {
            // An optional title: the next word unless it is an option, or
            // the folder of mixes when none was given yet.
            let mut title = String::new();
            if let Some(n) = it.peek() {
                if !n.starts_with("--") && !(dir.is_none() && Path::new(n.as_str()).is_dir()) {
                    title = it.next().cloned().unwrap_or_default();
                }
            }
            album = Some(AlbumJob {
                title,
                ..Default::default()
            });
            continue;
        }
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
                for w in v.split(',').filter(|w| !w.trim().is_empty()) {
                    let b = bundle_of(w.trim()).ok_or_else(|| format!("no bundle \"{w}\""))?;
                    bundles.push(b);
                }
            }
            "--out" => out = Some(PathBuf::from(val("a folder")?)),
            "--artist" => artist = val("a name")?,
            "--year" => {
                year = val("a year")?;
                if !(year.len() == 4 && year.chars().all(|c| c.is_ascii_digit())) {
                    return Err(format!("--year: four digits (got \"{year}\")"));
                }
            }
            "--genre" => genre = val("a genre")?,
            "--order" => {
                album_only.push("--order");
                album_opts.order = Some(PathBuf::from(val("a file")?));
            }
            "--markers" => {
                album_only.push("--markers");
                album_opts.markers = Some(PathBuf::from(val("a file")?));
            }
            "--titles" => {
                album_only.push("--titles");
                album_opts.titles = Some(PathBuf::from(val("a file")?));
            }
            "--sides" => {
                album_only.push("--sides");
                album_opts.side_per_file = match val("auto or files")?.to_lowercase().as_str() {
                    "auto" => false,
                    "files" | "file" => true,
                    v => return Err(format!("--sides: auto or files (got \"{v}\")")),
                };
            }
            "--between" => {
                album_only.push("--between");
                album_opts.album_dynamics =
                    Some(match val("even or album")?.to_lowercase().as_str() {
                        "even" => false,
                        "album" => true,
                        v => return Err(format!("--between: even or album (got \"{v}\")")),
                    });
            }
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
    if let Some(a) = album.as_mut() {
        let title = std::mem::take(&mut a.title);
        *a = AlbumJob {
            title,
            ..album_opts
        };
        for f in [&a.order, &a.markers, &a.titles].into_iter().flatten() {
            if !f.is_file() {
                return Err(format!("{} is not a file", f.display()));
            }
        }
    } else if let Some(o) = album_only.first() {
        return Err(format!("{o} belongs to --album"));
    }
    Ok(Job {
        out: out.unwrap_or_else(|| dir.join("Masters")),
        dir,
        style,
        target: target.unwrap_or(STYLES[style].default),
        bundle: *bundles.first().ok_or("--bundle is missing")?,
        more: bundles.get(1..).unwrap_or(&[]).to_vec(),
        artist,
        year,
        genre,
        album,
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
    deliverables(job, &mut p.deliver);
    p.deliver.folder = job.out.to_string_lossy().to_string();
    p.master = values;
    p.preset = s.preset.to_string();
    p.style = s.category.to_string();
    set_tags(&mut p, job);
    p
}

/// The job's bundles into the deliverables: each bundle's kinds are
/// added with its settings (12-inch vinyl, a C60, the digital files).
pub fn deliverables(job: &Job, d: &mut nirumasterlab_core::project::Deliver) {
    job.bundle.apply(d);
    for b in &job.more {
        let mut e = d.clone();
        b.apply(&mut e);
        if e.digital {
            d.digital = true;
            d.digital_bits = e.digital_bits;
            d.wav |= e.wav;
            d.flac |= e.flac;
            d.mp3 |= e.mp3;
            d.adm_report |= e.adm_report;
        }
        if e.cd {
            d.cd = true;
            d.ddp |= e.ddp;
            d.cue |= e.cue;
            d.cd_text |= e.cd_text;
            d.plant_docs |= e.plant_docs;
        }
        if e.vinyl {
            d.vinyl = true;
            d.vinyl_size = e.vinyl_size;
            d.vinyl_rpm = e.vinyl_rpm;
        }
        if e.tape {
            d.tape = true;
            d.tape_kind = e.tape_kind.clone();
            d.tape_tones = e.tape_tones;
        }
        d.aac |= e.aac;
        d.opus |= e.opus;
    }
}

/// The bundles in words ("Bandcamp + streaming, 12-inch LP").
fn bundle_names(job: &Job) -> String {
    std::iter::once(job.bundle)
        .chain(job.more.iter().copied())
        .map(|b| b.name())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `--artist`, `--year` and `--genre` into the album's fields.
fn set_tags(p: &mut Project, job: &Job) {
    for (v, field) in [
        (&job.artist, &mut p.album.artist),
        (&job.year, &mut p.album.year),
        (&job.genre, &mut p.album.genre),
    ] {
        if !v.trim().is_empty() {
            *field = v.trim().to_string();
        }
    }
}

/// A song start from a markers file: the file (index in the album's
/// files), the time (seconds; 0: the file's first song) and the title.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkerLine {
    pub file: usize,
    pub at: f64,
    pub title: String,
}

/// The file a markers or order line names: the same name, or the same
/// name without its extension (case is ignored).
fn find_file(files: &[PathBuf], name: &str) -> Option<usize> {
    let want = name.trim().trim_matches('"').to_lowercase();
    let base = |p: &PathBuf, stem: bool| {
        let x = if stem { p.file_stem() } else { p.file_name() };
        x.map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    files
        .iter()
        .position(|p| base(p, false) == want)
        .or_else(|| files.iter().position(|p| base(p, true) == want))
}

/// Read a markers file (0.60): CSV-like lines "file, time, title" (comma,
/// semicolon or tab; the title may hold commas; # starts a comment; a
/// header line is skipped), or TOML `[[marker]]` tables with `file`,
/// `time` (a string "1:42.477" or seconds) and `title`.
pub fn read_markers(path: &Path, files: &[PathBuf]) -> Result<Vec<MarkerLine>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut rows: Vec<(String, String, String)> = Vec::new();
    let is_toml = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("toml"));
    if is_toml {
        let doc = nirumasterlab_core::toml::parse(&text)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        for t in doc.array("marker") {
            let time = match t.get("time") {
                Some(v) => v
                    .as_str()
                    .map(|s| s.to_string())
                    .or_else(|| v.as_f64().map(|x| x.to_string()))
                    .unwrap_or_default(),
                None => String::new(),
            };
            rows.push((t.str("file"), time, t.str("title")));
        }
    } else {
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let sep = if l.contains('\t') {
                '\t'
            } else if l.contains(';') && !l.contains(',') {
                ';'
            } else {
                ','
            };
            let mut parts = l.splitn(3, sep).map(|x| x.trim().to_string());
            let file = parts.next().unwrap_or_default();
            let time = parts.next().unwrap_or_default();
            let title = parts
                .next()
                .unwrap_or_default()
                .trim_matches('"')
                .to_string();
            if time.eq_ignore_ascii_case("time") {
                continue;
            }
            rows.push((file, time, title));
        }
    }
    let mut out = Vec::new();
    for (k, (file, time, title)) in rows.into_iter().enumerate() {
        let f = find_file(files, &file).ok_or_else(|| {
            format!(
                "{} line {}: no file \"{file}\" in the album",
                path.display(),
                k + 1
            )
        })?;
        let at = if time.trim().is_empty() {
            0.0
        } else {
            parse_number(&time).filter(|v| *v >= 0.0).ok_or_else(|| {
                format!("{} line {}: not a time: \"{time}\"", path.display(), k + 1)
            })?
        };
        out.push(MarkerLine { file: f, at, title });
    }
    Ok(out)
}

/// The album's files: every audio file in the folder in name order, or
/// the ones an order file lists (a name a line), in its order.
pub fn album_files(job: &Job) -> Result<Vec<PathBuf>, String> {
    let all = audio_in(&job.dir);
    let Some(order) = job.album.as_ref().and_then(|a| a.order.as_ref()) else {
        return Ok(all);
    };
    let text = std::fs::read_to_string(order).map_err(|e| format!("{}: {e}", order.display()))?;
    let mut out = Vec::new();
    for l in text.lines().map(str::trim) {
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let k = find_file(&all, l)
            .ok_or_else(|| format!("{}: no audio file \"{l}\" in the folder", order.display()))?;
        if !out.contains(&all[k]) {
            out.push(all[k].clone());
        }
    }
    Ok(out)
}

/// The project that masters the files as one album (0.60): the style's
/// preset with the moves the whole record suggests, one target and one
/// level across it (Between songs from `--between`, else the style's),
/// the files as tracks in order, songs split at the markers file's
/// times, titles from the markers file, the titles file or the file
/// names, and sides per file when asked.
pub fn album_project(files: &[PathBuf], job: &Job) -> Result<Project, String> {
    let aj = job.album.clone().unwrap_or_default();
    if files.is_empty() {
        return Err(format!("no audio files in {}", job.dir.display()));
    }
    let s = &STYLES[job.style];
    let preset = nirumasterlab_core::presets::factory()
        .into_iter()
        .find(|p| p.name == s.preset);
    let mut values = preset.map(|p| p.values).unwrap_or_else(defaults);
    // The suggestion from the record as a whole (its first 20 minutes).
    let (mut l, mut r, mut rate) = (Vec::new(), Vec::new(), 0u32);
    for f in files {
        if let Ok(d) = nirumasterlab_core::decode::decode_file(f) {
            if rate == 0 {
                rate = d.rate;
            }
            if d.rate != rate || l.len() > rate as usize * 1200 {
                continue;
            }
            let a = &d.channels[0];
            let b = d.channels.get(1).unwrap_or(a);
            l.extend_from_slice(a);
            r.extend_from_slice(b);
        }
    }
    if !l.is_empty() {
        let a = nirumasterlab_core::analysis::analyze(&l, &r, rate);
        let f = nirumasterlab_core::suggest::features(&a);
        values =
            nirumasterlab_core::suggest::suggest_for(&f, job.style, &values, job.target).values;
    }
    drop((l, r));
    values[LOUDNESS] = PARAMS[LOUDNESS].sanitize(s.lufs_of(job.target));
    values[LEVEL_MATCH] = if aj.album_dynamics.unwrap_or(s.album_dynamics) {
        1.0
    } else {
        0.0
    };
    let mut p = Project::default();
    p.album.title = if aj.title.trim().is_empty() {
        job.dir
            .canonicalize()
            .unwrap_or_else(|_| job.dir.clone())
            .file_name()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_else(|| "Album".into())
    } else {
        aj.title.trim().to_string()
    };
    for (k, f) in files.iter().enumerate() {
        let stem = f
            .file_stem()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_default();
        p.tracks.push(Track {
            file: f.to_string_lossy().to_string(),
            title: clean_title(&stem),
            gap: if k == 0 { 0.0 } else { 2.0 },
            side: if aj.side_per_file {
                nirumasterlab_core::deliver::side_name(k)
            } else {
                String::new()
            },
            ..Default::default()
        });
    }
    // The first songs the markers file names (its titles win).
    let mut named = vec![false; files.len()];
    if let Some(m) = &aj.markers {
        for line in read_markers(m, files)? {
            let t = &mut p.tracks[line.file];
            if line.at <= 0.0 {
                if !line.title.trim().is_empty() {
                    t.title = line.title.trim().to_string();
                    named[line.file] = true;
                }
            } else {
                t.markers.push(nirumasterlab_core::project::TrackMarker {
                    at: line.at,
                    title: line.title.trim().to_string(),
                    ..Default::default()
                });
            }
        }
        for (t, f) in p.tracks.iter_mut().zip(files) {
            let len = nirumasterlab_core::decode::probe(f)
                .map(|x| x.frames as f64 / x.rate.max(1) as f64)
                .unwrap_or(0.0);
            let had = t.markers.len();
            t.tidy_markers(len);
            if t.markers.len() != had {
                return Err(format!(
                    "{}: a song start is outside the file or under 0.5 s from another",
                    f.display()
                ));
            }
        }
    }
    if let Some(tf) = &aj.titles {
        let text = std::fs::read_to_string(tf).map_err(|e| format!("{}: {e}", tf.display()))?;
        let titles: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        let songs = p.songs();
        for (&(i, k), title) in songs.iter().zip(&titles) {
            let t = &mut p.tracks[i];
            if k == 0 {
                if !named[i] {
                    t.title = title.to_string();
                }
            } else if t.markers[k - 1].title.is_empty() {
                t.markers[k - 1].title = title.to_string();
            }
        }
    }
    deliverables(job, &mut p.deliver);
    p.deliver.folder = job.out.to_string_lossy().to_string();
    p.master = values;
    p.preset = s.preset.to_string();
    p.style = s.category.to_string();
    set_tags(&mut p, job);
    Ok(p)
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

/// Master the files of an `--album` job as one album (0.60).
fn run_album(job: &Job) -> Vec<Done> {
    let s = &STYLES[job.style];
    let _ = std::fs::create_dir_all(&job.out);
    let made = album_files(job).and_then(|files| {
        let p = album_project(&files, job)?;
        Ok((files, p))
    });
    let (files, mut p) = match made {
        Ok(x) => x,
        Err(e) => {
            let d = Done {
                file: "album".into(),
                folder: None,
                verdicts: Vec::new(),
                error: Some(e),
                fixed: 0,
            };
            println!("{}", d.line());
            let _ = std::fs::write(
                job.out.join("Batch summary.txt"),
                format!("NIRUMASTERLAB batch\n\n{}\n", d.line()),
            );
            return vec![d];
        }
    };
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
    let songs = p.songs();
    eprintln!(
        "{}: {} songs from {} files, {} at {} ({:.1} LUFS), {}",
        p.album.title,
        songs.len(),
        files.len(),
        s.name,
        job.target.name(),
        s.lufs_of(job.target),
        bundle_names(job)
    );
    let prog = nirumasterlab_core::render::Progress::default();
    let d = match nirumasterlab_core::render::render(&p, &prog) {
        Ok(o) => Done {
            file: p.album.title.clone(),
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
            file: p.album.title.clone(),
            folder: None,
            verdicts: Vec::new(),
            error: Some(e),
            fixed,
        },
    };
    println!("{}", d.line());
    let mut text = format!(
        "NIRUMASTERLAB batch, {}\nAlbum {} by {}\nStyle {}, {} ({:.1} LUFS), between songs: {}, {}\nFrom {}\n\n",
        nirumasterlab_core::render::now_local().0,
        p.album.title,
        if p.album.artist.is_empty() { "(no artist)" } else { &p.album.artist },
        s.name,
        job.target.name(),
        s.lufs_of(job.target),
        if p.master[LEVEL_MATCH] >= 0.5 { "the album's dynamics" } else { "even" },
        bundle_names(job),
        job.dir.display()
    );
    for (i, k) in songs {
        let t = &p.tracks[i];
        let at = if k == 0 { 0.0 } else { t.markers[k - 1].at };
        let file = Path::new(&t.file)
            .file_name()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_default();
        text.push_str(&format!(
            "  {:2}. {}  ({file} at {}:{:06.3}{})\n",
            p.song_number(i, k),
            t.song_title(k),
            (at / 60.0) as u32,
            at % 60.0,
            if t.side.is_empty() {
                String::new()
            } else {
                format!(", side {}", t.side)
            }
        ));
    }
    text.push('\n');
    text.push_str(&d.line());
    text.push('\n');
    if let Some(f) = &d.folder {
        text.push_str(&format!("        {}\n", f.display()));
        // The project, to open in the app and adjust.
        let mut q = p.clone();
        let _ = q.save(&f.join(format!(
            "{}.{}",
            nirumasterlab_core::render::safe_name(&p, &p.album.title),
            nirumasterlab_core::project::EXT
        )));
    }
    let _ = std::fs::write(job.out.join("Batch summary.txt"), &text);
    println!(
        "{}. {}",
        if d.failed() { "Needs a fix" } else { "Done" },
        job.out.join("Batch summary.txt").display()
    );
    vec![d]
}

/// Master every file of the job; the summary is written and printed.
pub fn run(job: &Job) -> Vec<Done> {
    if job.album.is_some() {
        return run_album(job);
    }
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
        bundle_names(job)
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
        bundle_names(job),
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

    fn write_songs(path: &Path, lens: &[f32]) {
        let (l, r, _) = nirumasterlab_core::presets::test_songs(44100.0, lens);
        nirumasterlab_core::wav::write_file(
            path,
            44100,
            &[&l, &r],
            nirumasterlab_core::wav::SampleFormat::Int24,
            &Default::default(),
        )
        .unwrap();
    }

    #[test]
    fn markers_files_csv_and_toml() {
        let dir = std::env::temp_dir().join(format!("nmlab-mfile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let files = vec![dir.join("Side A.wav"), dir.join("Side B.flac")];
        let csv = dir.join("m.csv");
        std::fs::write(
            &csv,
            "file,time,title\n# the EP\nSide A.wav, 0, The Hill of Čachtice\nside a, 1:42.477, Blood for the Countess\nSide B;60.95;The Black Mist\n\"Side B.flac\"\t0\tNacht, und Nebel\n",
        )
        .unwrap();
        let m = read_markers(&csv, &files).unwrap();
        assert_eq!(m.len(), 4);
        assert_eq!((m[0].file, m[0].at), (0, 0.0));
        assert_eq!(m[0].title, "The Hill of Čachtice");
        assert_eq!((m[1].file, m[1].at), (0, 102.477));
        assert_eq!((m[2].file, m[2].at), (1, 60.95));
        assert_eq!(m[3].title, "Nacht, und Nebel");
        let toml = dir.join("m.toml");
        std::fs::write(
            &toml,
            "[[marker]]\nfile = \"Side A.wav\"\ntime = \"1:42.477\"\ntitle = \"Blood for the Countess\"\n\n[[marker]]\nfile = \"Side B\"\ntime = 60.95\ntitle = \"The Black Mist\"\n",
        )
        .unwrap();
        let t = read_markers(&toml, &files).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!((t[0].file, t[0].at), (0, 102.477));
        assert_eq!((t[1].file, t[1].at), (1, 60.95));
        for bad in ["Side C.wav, 1:00, x\n", "Side A.wav, soon, x\n"] {
            std::fs::write(&csv, bad).unwrap();
            assert!(read_markers(&csv, &files).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The owner's EP as an album batch, short: two files holding two
    /// songs each, in the order of an order file (a third file left
    /// out), songs from a markers file, every deliverable of three
    /// bundles, Unicode tags and ASCII names, a side per file and one
    /// level across the record.
    #[test]
    fn an_album_batch() {
        let dir = std::env::temp_dir().join(format!("nmlab-album-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_songs(&dir.join("Side B.wav"), &[5.95, 3.2]);
        write_songs(&dir.join("Side A.wav"), &[6.477, 3.6]);
        write_songs(&dir.join("Outtake.wav"), &[3.0]);
        std::fs::write(dir.join("order.txt"), "Side A.wav\nSide B.wav\n").unwrap();
        std::fs::write(
            dir.join("markers.csv"),
            "Side A.wav, 0, The Hill of Čachtice\nSide A.wav, 0:06.477, Blood for the Countess\nSide B.wav, 5.950, The Black Mist\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("titles.txt"),
            "Ignored\nIgnored too\nNacht und Nebel\n",
        )
        .unwrap();
        let out = dir.join("Out");
        let d = |p: &str| dir.join(p).to_string_lossy().to_string();
        let a = args(&[
            &dir.to_string_lossy(),
            "--album",
            "Čachtice",
            "--artist",
            "Funeral Curse",
            "--year",
            "2026",
            "--genre",
            "Black Metal",
            "--style",
            "Black Metal",
            "--target",
            "Balanced",
            "--bundle",
            "bandcamp,lp12,c60",
            "--order",
            &d("order.txt"),
            "--markers",
            &d("markers.csv"),
            "--titles",
            &d("titles.txt"),
            "--between",
            "even",
            "--out",
            &out.to_string_lossy(),
        ]);
        let job = parse(&a).unwrap();
        assert_eq!(job.more, vec![Bundle::Lp12, Bundle::CassetteC60]);
        let aj = job.album.clone().unwrap();
        assert_eq!(aj.title, "Čachtice");
        assert_eq!(aj.album_dynamics, Some(false));
        let code = cli(&a);
        let sum = std::fs::read_to_string(out.join("Batch summary.txt")).unwrap();
        assert_eq!(code, 0, "{sum}");
        assert!(
            sum.contains("2. Blood for the Countess  (Side A.wav at 0:06.477)"),
            "{sum}"
        );
        assert!(
            sum.contains("3. Nacht und Nebel  (Side B.wav at 0:00.000)"),
            "{sum}"
        );
        assert!(!sum.contains("Outtake"), "{sum}");
        let root = out.join("Cachtice");
        let names = [
            "01 The Hill of Cachtice",
            "02 Blood for the Countess",
            "03 Nacht und Nebel",
            "04 The Black Mist",
        ];
        for n in names {
            for ext in ["wav", "flac"] {
                assert!(
                    root.join(format!("Digital/{n}.{ext}")).exists(),
                    "{n}.{ext}"
                );
            }
        }
        for kind in ["Vinyl", "Tape"] {
            assert!(root.join(format!("{kind}/Side A.wav")).exists(), "{kind} A");
            assert!(root.join(format!("{kind}/Side B.wav")).exists(), "{kind} B");
            assert!(
                !root.join(format!("{kind}/Side C.wav")).exists(),
                "{kind} C"
            );
            let sheet =
                std::fs::read_to_string(root.join(format!("{kind}/Timing sheet.txt"))).unwrap();
            let b = &sheet[sheet.find("SIDE B").unwrap()..];
            assert!(b.contains(" 3. Nacht und Nebel"), "{sheet}");
            assert!(b.contains(" 4. The Black Mist"), "{sheet}");
        }
        // One level across the record: each file's songs together land on
        // the same loudness.
        let dec = |n: &str| {
            nirumasterlab_core::decode::decode_file(&root.join(format!("Digital/{n}.flac")))
                .unwrap()
                .channels
        };
        let mut louds = Vec::new();
        for pair in [[0, 1], [2, 3]] {
            let (x, y) = (dec(names[pair[0]]), dec(names[pair[1]]));
            let l = [x[0].as_slice(), y[0].as_slice()].concat();
            let r = [x[1].as_slice(), y[1].as_slice()].concat();
            louds.push(nirumasterlab_core::analysis::analyze(&l, &r, 44100).integrated);
        }
        assert!((louds[0] - louds[1]).abs() < 1.0, "{louds:?}");
        // Unicode tags.
        let bytes = std::fs::read(root.join(format!("Digital/{}.flac", names[0]))).unwrap();
        let info = nirumasterlab_core::flac::read_info(&bytes).unwrap();
        let tag = |k: &str| {
            info.tags
                .iter()
                .find(|t| t.0 == k)
                .map(|t| t.1.clone())
                .unwrap_or_default()
        };
        assert_eq!(tag("TITLE"), "The Hill of Čachtice");
        assert_eq!(tag("ALBUM"), "Čachtice");
        assert_eq!(tag("ARTIST"), "Funeral Curse");
        assert_eq!(tag("GENRE"), "Black Metal");
        assert_eq!(tag("DATE"), "2026");
        let mp3 = root.join(format!("Digital/{}.mp3", names[0]));
        if mp3.exists() {
            let o = std::process::Command::new("ffprobe")
                .args(["-v", "error", "-show_entries", "format_tags", "-of", "flat"])
                .arg(&mp3)
                .output();
            if let Ok(o) = o {
                let t = String::from_utf8_lossy(&o.stdout);
                assert!(t.contains("The Hill of Čachtice"), "{t}");
                assert!(t.contains("Funeral Curse"), "{t}");
            }
        }
        // The project is kept next to the deliverables.
        let p = Project::load(&root.join("Cachtice.nmlab")).unwrap();
        assert_eq!(p.songs().len(), 4);
        // A side per file when asked.
        let mut j2 = job.clone();
        j2.album.as_mut().unwrap().side_per_file = true;
        let files = album_files(&j2).unwrap();
        assert_eq!(files.len(), 2);
        let p2 = album_project(&files, &j2).unwrap();
        let sides: Vec<&str> = p2.tracks.iter().map(|t| t.side.as_str()).collect();
        assert_eq!(sides, ["A", "B"]);
        // Wrong album options.
        assert!(parse(&args(&[
            &dir.to_string_lossy(),
            "--style",
            "Doom",
            "--bundle",
            "lp12",
            "--markers",
            &d("markers.csv")
        ]))
        .is_err());
        assert!(parse(&args(&[
            &dir.to_string_lossy(),
            "--album",
            "--style",
            "Doom",
            "--bundle",
            "lp12",
            "--sides",
            "many"
        ]))
        .is_err());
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

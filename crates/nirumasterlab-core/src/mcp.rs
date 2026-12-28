//! `nirumasterlab mcp`: an MCP server on standard input and output, so an
//! agent program (Claude Code, OpenCode, Codex) can run a whole mastering
//! job without the window: open or create a project, add mixes, read the
//! analysis, problem spots and checks, change it through the command
//! layer ([`crate::command`]), render and read the reports.
//!
//! Safe by default:
//! - It never deletes, moves or overwrites a user's file. A new project
//!   is only made where no file is; a project is only saved to its own
//!   `.nmlab` file; mixes are read, never written.
//! - Renders go to the project's deliverables folder, which no tool can
//!   change (the user sets it in the app).
//! - Every change is a command checked against the project first, and
//!   `undo` takes it back.
//! - Nothing is sent anywhere by this server: it answers the agent that
//!   started it, on this machine.
use crate::ai::measure::{profile, Profile};
use crate::ai::payload::{outgoing, Input};
use crate::analysis::Analysis;
use crate::command::{self, Command};
use crate::offline::{self, Level};
use crate::params::{LEVEL_MODE, LOUDNESS};
use crate::project::{Project, Track};
use crate::timeline::{self, Lengths};
use niruai::json::{self, Value};
use niruai::mcp::{obj, s, Tools};
use niruai::ToolSpec;
use std::path::{Path, PathBuf};

/// What is known about a track's sound (by its content).
#[derive(Clone, Debug)]
pub struct Measured {
    pub mix: Analysis,
    pub master: Analysis,
    pub profile: Profile,
}

/// A track measured: the mix, the master with the project's settings,
/// and the master's rows and spots over time.
pub fn measure_track(p: &Project, i: usize) -> Result<Measured, String> {
    let (l, r, rate) = timeline::compose_track(p, i)?;
    let mix = crate::analysis::analyze(&l, &r, rate);
    let values = &p.master;
    let offset = p.tracks.get(i).map(|t| t.offset).unwrap_or(0.0);
    let level = if values[LEVEL_MODE] >= 0.5 {
        Level::Manual
    } else if let Some(lk) = &p.level_lock {
        Level::Fixed {
            auto_in: lk.auto_in,
            drive: lk.drive + offset,
        }
    } else {
        Level::Auto {
            target: values[LOUDNESS] + offset,
        }
    };
    let (a, b, _) = offline::render_track(
        values,
        crate::chain::Profile::Master,
        &p.tone_of(i),
        &l,
        &r,
        rate,
        level,
    );
    let master = crate::analysis::analyze(&a, &b, rate);
    let profile = profile(&a, &b, rate);
    Ok(Measured {
        mix,
        master,
        profile,
    })
}

/// The session: the project being worked on and its undo steps.
#[derive(Default)]
pub struct Server {
    pub project: Option<Project>,
    undo: Vec<(String, Project)>,
    /// Measurements by what they were made from.
    measured: Vec<(String, Measured)>,
    last: Option<crate::render::Outcome>,
}

const AUDIO: &[&str] = &["wav", "flac", "aif", "aiff", "mp3", "ogg", "w64", "rf64"];

fn arr_str(v: &Value, k: &str) -> Vec<String> {
    v.get(k)
        .and_then(Value::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn path_arg(v: &Value, k: &str) -> Result<PathBuf, String> {
    let p = v
        .get(k)
        .and_then(Value::as_str)
        .filter(|x| !x.trim().is_empty())
        .ok_or_else(|| format!("{k} is missing"))?;
    Ok(niruai::http::expand_path(p.trim(), Path::new(".")))
}

fn spec(name: &str, description: &str, schema: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: description.into(),
        input_schema: schema.into(),
    }
}

const NONE: &str = r#"{"type":"object","properties":{}}"#;

impl Server {
    fn p(&self) -> Result<&Project, String> {
        self.project
            .as_ref()
            .ok_or_else(|| "no project: call open_project or create_project first".into())
    }

    fn lengths(&self) -> Result<Lengths, String> {
        timeline::probe_lengths(self.p()?).map(|x| x.0)
    }

    /// Change the project as one undo step.
    fn change(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Project) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let before = self.p()?.clone();
        let p = self.project.as_mut().ok_or("no project")?;
        match f(p) {
            Ok(v) => {
                if *p != before {
                    self.undo.push((label.to_string(), before));
                }
                Ok(v)
            }
            Err(e) => {
                *p = before;
                Err(e)
            }
        }
    }

    fn key(p: &Project, i: usize) -> String {
        let t = &p.tracks[i];
        let mut v = p.master.clone();
        crate::params::neutral_listening(&mut v);
        format!(
            "{}|{:?}|{:?}|{:?}|{:?}",
            p.resolve(&t.file).display(),
            (t.start, t.end, &t.clips, t.offset, t.gain),
            t.chain(),
            v,
            p.level_lock
        )
    }

    fn measured(&mut self, i: usize) -> Result<Measured, String> {
        let p = self.p()?.clone();
        let k = Self::key(&p, i);
        if let Some(m) = self.measured.iter().find(|x| x.0 == k) {
            return Ok(m.1.clone());
        }
        let m = measure_track(&p, i)?;
        self.measured.push((k, m.clone()));
        if self.measured.len() > 64 {
            self.measured.remove(0);
        }
        Ok(m)
    }

    fn summary(&self) -> Result<Value, String> {
        let p = self.p()?;
        let lens = self.lengths().ok();
        let lay = lens.as_ref().map(|l| timeline::layout(p, l));
        let tracks = p
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let len = lay
                    .as_ref()
                    .and_then(|l| l.tracks.get(i))
                    .map(|x| x.end - x.start)
                    .unwrap_or(0.0);
                // The songs track markers start inside this file, with
                // their album numbers (the commands' track numbers).
                let songs: Vec<Value> = t
                    .markers
                    .iter()
                    .enumerate()
                    .map(|(k, m)| {
                        obj(vec![
                            ("track", Value::Num(p.song_number(i, k + 1) as f64)),
                            ("title", s(&m.title)),
                            ("starts_in_track_at", s(&command::time_text(m.at))),
                            ("isrc", s(&m.isrc)),
                        ])
                    })
                    .collect();
                obj(vec![
                    ("track", Value::Num(p.song_number(i, 0) as f64)),
                    ("songs_inside", Value::Arr(songs)),
                    ("title", s(&t.title)),
                    ("file", s(&p.resolve(&t.file).display().to_string())),
                    ("starts_in_file_at", s(&command::time_text(t.start))),
                    ("length", s(&command::time_text(len))),
                    ("gap_before_s", Value::Num(t.gap)),
                    ("isrc", s(&t.isrc)),
                ])
            })
            .collect();
        let a = &p.album;
        Ok(obj(vec![
            (
                "path",
                s(&p.path
                    .as_ref()
                    .map(|x| x.display().to_string())
                    .unwrap_or_default()),
            ),
            (
                "album",
                obj(vec![
                    ("title", s(&a.title)),
                    ("artist", s(&a.artist)),
                    ("genre", s(&a.genre)),
                    ("year", s(&a.year)),
                    ("upc", s(&a.upc)),
                ]),
            ),
            ("tracks", Value::Arr(tracks)),
            ("style", s(&p.style)),
            ("preset", s(&p.preset)),
            ("target_lufs", Value::Num(p.master[LOUDNESS] as f64)),
            ("deliverables_folder", s(&p.out_dir().display().to_string())),
            (
                "notes",
                Value::Arr(
                    p.notes
                        .iter()
                        .map(|n| {
                            s(&format!(
                                "{}{}{}",
                                if n.track > 0 {
                                    format!("track {}: ", n.track)
                                } else {
                                    String::new()
                                },
                                if n.when().is_empty() {
                                    String::new()
                                } else {
                                    format!("at {}: ", n.when())
                                },
                                n.text
                            ))
                        })
                        .collect(),
                ),
            ),
        ]))
    }

    fn checks(&mut self) -> Result<Vec<String>, String> {
        let p = self.p()?.clone();
        let lens = self.lengths()?;
        let lay = timeline::layout(&p, &lens);
        let mut masters = Vec::new();
        for i in 0..p.tracks.len() {
            masters.push(self.measured(i).ok().map(|m| m.master));
        }
        let reports = self.last.as_ref().map(|o| o.reports.as_slice());
        let st = crate::readiness::summary(&crate::readiness::Input {
            project: &p,
            master: &p.master,
            masters: masters.iter().map(|m| m.as_ref()).collect(),
            lengths: lay.tracks.iter().map(|s| s.end - s.start).collect(),
            reports,
        });
        Ok(crate::ai::payload::check_lines(&st))
    }
}

impl Tools for Server {
    fn info(&self) -> (String, String) {
        ("nirumasterlab".into(), env!("CARGO_PKG_VERSION").into())
    }

    fn instructions(&self) -> String {
        "NIRUMASTERLAB, a mastering app, without its window. Open or create a project (.nmlab), add the mix files, read the analysis (loudness over time, tonal balance, problem spots) and the checks, change the project with `change` (the command layer; each call is one undo step), render the deliverables and read the reports. It never deletes or overwrites the user's files. Tracks are numbered from 1; times are \"m:ss.mmm\" into a track.".into()
    }

    fn specs(&self) -> Vec<ToolSpec> {
        vec![
            spec("create_project", "Make a new project file (.nmlab) where no file is yet, and work on it. Optional mix files are added as tracks.", r#"{"type":"object","properties":{"path":{"type":"string","description":"The new .nmlab file"},"files":{"type":"array","items":{"type":"string"}}},"required":["path"]}"#),
            spec("open_project", "Open a project file (.nmlab) to work on.", r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#),
            spec("save_project", "Save the project to its own file.", NONE),
            spec("add_files", "Add mix files (WAV, FLAC, AIFF, MP3, Ogg) as tracks at the end, in the order given. The files are read, never changed.", r#"{"type":"object","properties":{"files":{"type":"array","items":{"type":"string"}}},"required":["files"]}"#),
            spec("read_project", "The project: album, tracks (title, file, start in the file, length, gap, and the songs that start inside a file: track numbers count every song), style, preset, target, deliverables folder, notes.", NONE),
            spec("analyze", "Measure tracks (all, or one) as the app does: the mix and the master with the current settings (loudness, range, true peak, PLR, tonal balance against a modern master), the master's rows over time (level and low, mud, harsh and top bands) and its problem spots. Takes a few seconds a track.", r#"{"type":"object","properties":{"track":{"type":"integer","minimum":1}}}"#),
            spec("checks", "The checks of every deliverable (OK, CHECK, FIX, NOTE) with what to do; after render, from the reports.", NONE),
            spec("options", "What can be set: the styles, the deliverable bundles and formats, the album and track fields, and every sound setting with its range.", NONE),
            spec("change", &format!("Change the project: a list of commands, applied in order as ONE undo step (all or nothing). Commands:\n{}", crate::ai::tasks::commands_text()), r#"{"type":"object","properties":{"commands":{"type":"array","items":{"type":"object"}}},"required":["commands"]}"#),
            spec("refine_time", "Move a time in a track to the nearest onset (a hit starts) or quiet point (a gap) in the audio, within 1.5 s: for song starts (add_marker) from a client's text.", r#"{"type":"object","properties":{"track":{"type":"integer","minimum":1},"at":{"type":"string"},"kind":{"type":"string","enum":["onset","quiet"]}},"required":["track","at"]}"#),
            spec("undo", "Take back the last change.", NONE),
            spec("render", "Render every deliverable the project has on to its deliverables folder (it saves the project first). Returns the folder and each report's verdict. Can take minutes.", NONE),
            spec("read_report", "The reports of the last render as text (one kind: Digital, CD, Vinyl, Tape; or all).", r#"{"type":"object","properties":{"kind":{"type":"string"}}}"#),
        ]
    }

    fn call(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "create_project" => {
                let path = path_arg(args, "path")?;
                if path.extension().is_none_or(|e| e != "nmlab") {
                    return Err("a project file ends in .nmlab".into());
                }
                if path.exists() {
                    return Err(format!(
                        "{} is there already: open it (a file is never overwritten)",
                        path.display()
                    ));
                }
                let mut p = Project {
                    path: Some(path.clone()),
                    ..Default::default()
                };
                p.deliver.folder = crate::easy::MASTERS_FOLDER.into();
                self.project = Some(p);
                self.undo.clear();
                self.last = None;
                let files = arr_str(args, "files");
                if !files.is_empty() {
                    self.call(
                        "add_files",
                        &obj(vec![(
                            "files",
                            Value::Arr(files.iter().map(|f| s(f)).collect()),
                        )]),
                    )?;
                    self.undo.clear();
                }
                let p = self.project.as_mut().ok_or("no project")?;
                p.save(&path)?;
                self.summary()
            }
            "open_project" => {
                let path = path_arg(args, "path")?;
                let p = Project::load(&path)?;
                self.project = Some(p);
                self.undo.clear();
                self.last = None;
                self.summary()
            }
            "save_project" => {
                let p = self.project.as_mut().ok_or("no project")?;
                let path = p.path.clone().ok_or("the project has no file")?;
                p.save(&path)?;
                Ok(obj(vec![("saved", s(&path.display().to_string()))]))
            }
            "add_files" => {
                let files = arr_str(args, "files");
                if files.is_empty() {
                    return Err("no files".into());
                }
                let mut paths = Vec::new();
                for f in &files {
                    let p = niruai::http::expand_path(f, Path::new("."));
                    let ok = p
                        .extension()
                        .map(|e| e.to_string_lossy().to_lowercase())
                        .is_some_and(|e| AUDIO.contains(&e.as_str()));
                    if !ok || !p.is_file() {
                        return Err(format!("{f}: not an audio file"));
                    }
                    crate::decode::probe(&p).map_err(|e| format!("{f}: {e}"))?;
                    paths.push(std::fs::canonicalize(&p).unwrap_or(p));
                }
                let n = paths.len();
                self.change("Add files", |p| {
                    for f in paths {
                        let title = f
                            .file_stem()
                            .map(|x| x.to_string_lossy().to_string())
                            .unwrap_or_default();
                        p.tracks.push(Track {
                            file: f.to_string_lossy().to_string(),
                            title,
                            ..Default::default()
                        });
                    }
                    Ok(Value::Null)
                })?;
                Ok(obj(vec![("added", Value::Num(n as f64))]))
            }
            "read_project" => self.summary(),
            "analyze" => {
                let p = self.p()?.clone();
                // A track number counts songs (a song start inside a file
                // is one): the file's audio is measured.
                let songs = p.songs();
                let which: Vec<usize> = match args.get("track").and_then(Value::as_f64) {
                    Some(t) if t >= 1.0 && (t as usize) <= songs.len() => {
                        vec![songs[t as usize - 1].0]
                    }
                    Some(t) => return Err(format!("there is no track {t}")),
                    None => (0..p.tracks.len()).collect(),
                };
                let lens = self.lengths()?;
                let lay = timeline::layout(&p, &lens);
                let mut ms = Vec::new();
                for i in 0..p.tracks.len() {
                    ms.push(if which.contains(&i) {
                        Some(self.measured(i)?)
                    } else {
                        None
                    });
                }
                let checks = self.checks().unwrap_or_default();
                let data = outgoing(&Input {
                    project: &p,
                    master: &p.master,
                    lengths: lay.tracks.iter().map(|s| s.end - s.start).collect(),
                    mixes: ms.iter().map(|m| m.as_ref().map(|x| &x.mix)).collect(),
                    masters: ms.iter().map(|m| m.as_ref().map(|x| &x.master)).collect(),
                    profiles: ms.iter().map(|m| m.as_ref().map(|x| &x.profile)).collect(),
                    checks,
                    names: true,
                });
                json::parse(&data.text)
            }
            "checks" => Ok(Value::Arr(self.checks()?.iter().map(|c| s(c)).collect())),
            "options" => Ok(options()),
            "change" => {
                let list = args.get("commands").cloned().unwrap_or(Value::Null);
                let cmds: Vec<Command> = command::list_from_json(&list)
                    .into_iter()
                    .collect::<Result<_, _>>()?;
                if cmds.is_empty() {
                    return Err("no commands".into());
                }
                let mut lens = self.lengths()?;
                let label = cmds
                    .iter()
                    .map(|c| c.describe(self.project.as_ref().unwrap_or(&Project::default())))
                    .collect::<Vec<_>>()
                    .join("; ");
                let said = self.change(&label, |p| {
                    let mut said = Vec::new();
                    for c in &cmds {
                        let before = p.clone();
                        said.push(s(&c.apply(p, &lens)?));
                        lens = crate::ai::cards::lengths_after(&lens, c, &before, p);
                    }
                    Ok(Value::Arr(said))
                })?;
                Ok(obj(vec![
                    ("done", said),
                    ("undo_steps", Value::Num(self.undo.len() as f64)),
                ]))
            }
            "refine_time" => {
                let p = self.p()?.clone();
                let t = args.get("track").and_then(Value::as_f64).unwrap_or(0.0) as usize;
                let Some(&(ti, k)) = p.songs().get(t.wrapping_sub(1)) else {
                    return Err(format!("there is no track {t}"));
                };
                // The time is in the song; the audio is its file's.
                let base = command::song_base(&p, ti, k);
                let at = args
                    .get("at")
                    .and_then(command::parse_time)
                    .ok_or("at is missing (a time)")?;
                let kind = crate::ai::refine::Kind::parse(
                    args.get("kind").and_then(Value::as_str).unwrap_or("quiet"),
                );
                let (l, r, rate) = timeline::compose_track(&p, ti)?;
                let x = crate::ai::refine::refine(&l, &r, rate, base + at, kind);
                let got = (x.at - base).max(0.0);
                Ok(obj(vec![
                    ("at", s(&command::time_text(got))),
                    ("seconds", Value::Num((got * 1000.0).round() / 1000.0)),
                    ("why", s(&x.why)),
                ]))
            }
            "undo" => {
                let (label, before) = self.undo.pop().ok_or("nothing to undo")?;
                self.project = Some(before);
                Ok(obj(vec![("undone", s(&label))]))
            }
            "render" => {
                let p = self.project.as_mut().ok_or("no project")?;
                let path = p.path.clone().ok_or("the project has no file")?;
                p.save(&path)?;
                let p = p.clone();
                let prog = crate::render::Progress::default();
                let o = crate::render::render(&p, &prog)?;
                let v = obj(vec![
                    ("folder", s(&o.folder.display().to_string())),
                    (
                        "reports",
                        Value::Arr(
                            o.reports
                                .iter()
                                .map(|r| {
                                    obj(vec![
                                        ("kind", s(&r.kind)),
                                        ("verdict", s(r.verdict().word())),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                ]);
                self.last = Some(o);
                Ok(v)
            }
            "read_report" => {
                let o = self.last.as_ref().ok_or("no render yet in this session")?;
                let kind = args.get("kind").and_then(Value::as_str).unwrap_or("");
                let text: Vec<String> = o
                    .reports
                    .iter()
                    .filter(|r| kind.is_empty() || r.kind.eq_ignore_ascii_case(kind))
                    .map(|r| r.text())
                    .collect();
                if text.is_empty() {
                    return Err(format!("no {kind} report"));
                }
                Ok(s(&text.join("\n\n")))
            }
            _ => Err(format!("no tool {name:?}")),
        }
    }
}

/// The choices, for the `options` tool.
pub fn options() -> Value {
    use crate::easy::{listed, Bundle, STYLES};
    obj(vec![
        (
            "styles",
            Value::Arr(
                listed()
                    .into_iter()
                    .map(|i| {
                        let st = &STYLES[i];
                        obj(vec![
                            ("name", s(st.name)),
                            (
                                "dynamic_balanced_loud_lufs",
                                Value::Arr(st.lufs.iter().map(|x| Value::Num(*x as f64)).collect()),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "bundles",
            Value::Arr(
                Bundle::ALL
                    .iter()
                    .map(|b| s(&format!("{}: {} ({})", b.key(), b.name(), b.help())))
                    .collect(),
            ),
        ),
        (
            "formats",
            Value::Arr(command::FORMATS.iter().map(|f| s(f)).collect()),
        ),
        (
            "album_fields",
            Value::Arr(command::ALBUM_FIELDS.iter().map(|f| s(f)).collect()),
        ),
        (
            "track_fields",
            Value::Arr(command::TRACK_FIELDS.iter().map(|f| s(f)).collect()),
        ),
        ("settings", s(&crate::ai::tasks::settable())),
    ])
}

/// Serve on standard input and output until it closes. `--project FILE`
/// opens a project first.
pub fn run(args: &[String]) -> i32 {
    let mut srv = Server::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--project" {
            if let Some(f) = it.next() {
                match Project::load(Path::new(f)) {
                    Ok(p) => srv.project = Some(p),
                    Err(e) => {
                        eprintln!("{e}");
                        return 2;
                    }
                }
            }
        }
    }
    let stdin = std::io::stdin();
    niruai::mcp::serve(&mut srv, stdin.lock(), std::io::stdout().lock());
    0
}

#[cfg(test)]
mod tests;

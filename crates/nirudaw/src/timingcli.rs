//! 1.11.0 quant2: the timing commands for scripts.
//!
//! - `nirudaw timing PROJECT --tracks "TOM L,TOM R,CONGAS" [--guide TRACK]
//!   [--reference grid|local|track:NAME] [--range BEAT:BEAT]... [--songs
//!   A,B]`: the TIMING CHECK report per song (or part). 1.12.1: of what
//!   plays, so after QUANTIZE AUDIO the warped takes (`*-warp.wav`).
//! - `nirudaw quantize PROJECT --tracks ... [--guide ...] [--preset NAME]
//!   [settings] [--range BEAT:BEAT]... [--source drums|bass|guitar]
//!   [--apply]`: QUANTIZE AUDIO as the dialog's APPLY (`quantize::run`,
//!   the engine's render); without `--apply` what it would move.
//! - `nirudaw tempo-from PROJECT --tracks "A,B" [--range BEAT:BEAT]...
//!   [--smooth BARS] [--edges outside|inside] [--apply]`: TEMPO MAP FROM
//!   TRACK.
//!
//! `--apply` refuses a project that is open: in the running NIRUDAW, in a
//! DAW on this computer or on another one (NIRUVAULT's lock). It keeps
//! the project as it was as a version first (as RESTORE does), then
//! saves.
use crate::model::{ClipData, Project};
use crate::quantize::{self as qz, Opts, Reference, Settings};
use crate::tempo::TempoMap;
use std::path::{Path, PathBuf};

/// Flags that take a value.
const VALUED: [&str; 19] = [
    "--tracks",
    "--guide",
    "--reference",
    "--range",
    "--songs",
    "--preset",
    "--source",
    "--grid",
    "--strength",
    "--window",
    "--swing",
    "--only-off-by",
    "--groove-bars",
    "--flam-guard",
    "--sensitivity",
    "--crossfade",
    "--smooth",
    "--edges",
    "--track",
];

struct Args {
    pos: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

impl Args {
    fn parse(a: &[String]) -> Result<Args, String> {
        let mut pos = Vec::new();
        let mut flags = Vec::new();
        let mut i = 0;
        while i < a.len() {
            let x = &a[i];
            if let Some(f) = x.strip_prefix("--") {
                let (name, inline) = match f.split_once('=') {
                    Some((n, v)) => (format!("--{n}"), Some(v.to_string())),
                    None => (x.clone(), None),
                };
                if VALUED.contains(&name.as_str()) {
                    let v = match inline {
                        Some(v) => v,
                        None => {
                            i += 1;
                            a.get(i).cloned().ok_or(format!("{name} needs a value"))?
                        }
                    };
                    flags.push((name, Some(v)));
                } else {
                    flags.push((name, None));
                }
            } else {
                pos.push(x.clone());
            }
            i += 1;
        }
        Ok(Args { pos, flags })
    }

    fn get(&self, f: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|x| x.0 == f)
            .and_then(|x| x.1.as_deref())
    }

    fn all(&self, f: &str) -> Vec<&str> {
        self.flags
            .iter()
            .filter(|x| x.0 == f)
            .filter_map(|x| x.1.as_deref())
            .collect()
    }

    fn has(&self, f: &str) -> bool {
        self.flags.iter().any(|x| x.0 == f)
    }

    fn num(&self, f: &str) -> Result<Option<f32>, String> {
        self.get(f)
            .map(|v| {
                v.trim_end_matches('%')
                    .trim_end_matches("ms")
                    .trim()
                    .parse::<f32>()
                    .map_err(|_| format!("{f}: a number, not {v:?}"))
            })
            .transpose()
    }
}

fn fail(e: impl std::fmt::Display) -> i32 {
    eprintln!("nirudaw: {e}");
    1
}

/// A track by its name (case does not matter).
fn track_id(p: &Project, name: &str) -> Result<u32, String> {
    let n = name.trim();
    p.tracks
        .iter()
        .find(|t| t.name == n)
        .or_else(|| p.tracks.iter().find(|t| t.name.eq_ignore_ascii_case(n)))
        .map(|t| t.id)
        .ok_or_else(|| {
            let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
            format!("no track {n:?} (the tracks: {})", names.join(", "))
        })
}

fn track_list(p: &Project, s: &str) -> Result<Vec<u32>, String> {
    let v: Result<Vec<u32>, String> = s
        .split(',')
        .filter(|x| !x.trim().is_empty())
        .map(|x| track_id(p, x))
        .collect();
    let v = v?;
    if v.is_empty() {
        return Err("--tracks: at least one track".into());
    }
    Ok(v)
}

/// The ranges (beats) of `--range A:B` (repeatable) and `--songs`
/// (names or numbers from 1); None: the whole project.
fn ranges(p: &Project, a: &Args) -> Result<Option<Vec<(f64, f64)>>, String> {
    let mut v = Vec::new();
    for r in a.all("--range") {
        let (x, y) = r
            .split_once(':')
            .ok_or(format!("--range {r:?}: BEAT:BEAT"))?;
        let (x, y): (f64, f64) = (
            x.trim()
                .parse()
                .map_err(|_| format!("--range {r:?}: BEAT:BEAT"))?,
            y.trim()
                .parse()
                .map_err(|_| format!("--range {r:?}: BEAT:BEAT"))?,
        );
        if y <= x {
            return Err(format!("--range {r:?}: the end after the start"));
        }
        v.push((x, y));
    }
    if let Some(s) = a.get("--songs") {
        for w in s.split(',').map(str::trim).filter(|w| !w.is_empty()) {
            let song = match w.parse::<usize>() {
                Ok(n) if n >= 1 && n <= p.songs.len() => &p.songs[n - 1],
                _ => p
                    .songs
                    .iter()
                    .find(|x| x.name.eq_ignore_ascii_case(w))
                    .ok_or(format!("no song {w:?}"))?,
            };
            v.push((song.start, song.end));
        }
    }
    Ok((!v.is_empty()).then_some(v))
}

/// The project folder, loaded.
fn load(a: &Args) -> Result<(PathBuf, Project), String> {
    let dir = a
        .pos
        .first()
        .map(PathBuf::from)
        .ok_or("which project? (its folder)")?;
    let p = crate::project::load(&dir, false)?;
    Ok((dir, p))
}

/// Err when the project in `dir` is open: in the running NIRUDAW's engine,
/// or (NIRUVAULT) in a DAW here or on another computer.
pub fn refuse_if_open(dir: &Path) -> Result<(), String> {
    let me = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if let Some(open) = engine_project() {
        let open = std::fs::canonicalize(&open).unwrap_or(open);
        if open == me {
            return Err(format!(
                "{} is open in NIRUDAW: close it there (or open another project) first",
                dir.display()
            ));
        }
    }
    if let Some(who) = vault_lock(&me) {
        return Err(format!(
            "{} is open {who} (NIRUVAULT): close it there first",
            dir.display()
        ));
    }
    Ok(())
}

/// The project the running engine has open, if one runs.
fn engine_project() -> Option<PathBuf> {
    use crate::ipc::{send, Framer, ToEngine};
    use std::os::unix::io::AsRawFd;
    let mut s = std::os::unix::net::UnixStream::connect(crate::ipc::socket_path()).ok()?;
    send(
        &mut s,
        &ToEngine::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
            pid: std::process::id(),
        },
    )
    .ok()?;
    let _ = s.set_nonblocking(true);
    let t = std::time::Instant::now();
    let mut f = Framer::default();
    let mut found = None;
    'outer: while t.elapsed() < std::time::Duration::from_secs(3) {
        let mut pfd = libc::pollfd {
            fd: s.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd.
        unsafe { libc::poll(&mut pfd, 1, 200) };
        let gone = f.fill(&mut s).is_err();
        while let Some(m) = f.next::<serde_json::Value>() {
            let Ok(m) = m else { break 'outer };
            if m.get("t").and_then(|v| v.as_str()) == Some("project") {
                found = m.get("dir").and_then(|d| d.as_str()).map(PathBuf::from);
                break 'outer;
            }
        }
        if gone {
            break;
        }
    }
    let _ = send(&mut s, &ToEngine::Bye { quit: false });
    found
}

/// Who holds the project at `dir` in NIRUVAULT ("on niruxwork in REAPER
/// since 19:10", "in a DAW on this computer"), if anyone.
fn vault_lock(dir: &Path) -> Option<String> {
    let prog = crate::vault::program()?;
    let mut child = std::process::Command::new(prog)
        .args(["status", "--json"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let t = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t.elapsed() < std::time::Duration::from_secs(10) => {
                std::thread::sleep(std::time::Duration::from_millis(50))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    std::io::Read::read_to_string(child.stdout.as_mut()?, &mut out).ok()?;
    lock_in_status(&out, dir, crate::project::now_secs() as i64)
}

/// `vault_lock`'s reading of `niruvault status --json` for `dir` at
/// time `now`.
pub fn lock_in_status(json: &str, dir: &Path, now: i64) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let p = v.get("projects")?.as_array()?.iter().find(|x| {
        x.get("path")
            .and_then(|p| p.as_str())
            .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(p)) == dir)
            .unwrap_or(false)
    })?;
    if let Some(l) = p.get("lock").filter(|l| !l.is_null()) {
        let expires = l.get("expires").and_then(|e| e.as_i64()).unwrap_or(0);
        if expires == 0 || expires > now {
            let host = l.get("host").and_then(|h| h.as_str()).unwrap_or("?");
            let app = l.get("app").and_then(|h| h.as_str()).unwrap_or("");
            let app = match app {
                "" | "daw" => String::new(),
                "nirudaw" => " in NIRUDAW".into(),
                "reaper" => " in REAPER".into(),
                o => format!(" in {o}"),
            };
            return Some(format!("on {host}{app}"));
        }
    }
    if p.get("open_here").is_some_and(|o| !o.is_null()) {
        return Some("in a DAW on this computer".into());
    }
    None
}

/// Keep the project on disk as a version (as RESTORE keeps the project
/// as it is before), then save `p`.
pub(crate) fn save_with_version(dir: &Path, p: &Project) -> Result<(), String> {
    if let Ok(text) = std::fs::read(dir.join("project.json")) {
        crate::project::write_version(dir, &text, crate::project::now_secs())
            .map_err(|e| format!("could not keep the project first: {e}"))?;
    }
    crate::project::save(dir, p)
}

// ------------------------------------------------------- the clips

/// A clip of the first `--tracks` track and the clips recorded with it on
/// the others (`quantize::partners` with the edit groups left out: the
/// tracks named are the ones that move).
struct Group {
    clips: Vec<(u32, (String, u64), String)>,
    start: f64,
    frames: u64,
}

/// The groups of `tracks`, read from what plays (`played`: `timing`) or
/// from the recordings (QUANTIZE AUDIO quantizes again from them).
fn groups(p: &Project, tracks: &[u32], played: bool) -> Vec<Group> {
    let Some(lead) = p.track(tracks[0]) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for c in &lead.clips {
        let ClipData::Audio { frames, .. } = &c.data else {
            continue;
        };
        let across: Vec<u32> = tracks[1..]
            .iter()
            .filter_map(|t| p.track(*t))
            .flat_map(|t| t.clips.iter())
            .filter(|x| (x.start - c.start).abs() < 1e-9)
            .map(|x| x.id)
            .collect();
        let clips = qz::partners(p, c.id, &across, true);
        // 1.12.1: what plays (a quantized clip's warped take).
        let clips = if played {
            qz::as_played(p, clips)
        } else {
            clips
        };
        if !clips.is_empty() {
            out.push(Group {
                clips,
                start: c.start,
                frames: *frames,
            });
        }
    }
    out
}

/// The frames of group `g` that beats `r` cover (None: none).
fn frames_in(tm: &TempoMap, g: &Group, r: (f64, f64)) -> Option<(u64, u64)> {
    let s0 = tm.beat_to_sample(g.start);
    let a = (tm.beat_to_sample(r.0) - s0).round().max(0.0) as u64;
    let b = ((tm.beat_to_sample(r.1) - s0).round().max(0.0) as u64).min(g.frames);
    (b > a).then_some((a, b))
}

/// The settings from the flags: a preset, then each setting given.
fn settings(p: &Project, a: &Args, tracks: &[u32]) -> Result<Settings, String> {
    let name = p
        .track(tracks[0])
        .map(|t| t.name.clone())
        .unwrap_or_default();
    let source = match a.get("--source") {
        None => crate::warp::Source::for_name(&name),
        Some(s) => match s.to_ascii_lowercase().as_str() {
            "drums" | "percussion" => crate::warp::Source::Drums,
            "bass" => crate::warp::Source::Bass,
            "guitar" => crate::warp::Source::Guitar,
            o => return Err(format!("--source {o:?}: drums, bass or guitar")),
        },
    };
    // The dialog's defaults: 1/16, 100 %, no swing, window 100 %, 50 %,
    // 4 ms (GRID and STRENGTH follow the view there).
    let (mut strength, mut swing, mut window) = (100.0f32, 0.0f32, 100.0f32);
    let mut o = Opts::default();
    if let Some(n) = a.get("--preset") {
        let all = qz::all_presets();
        let pr = all
            .iter()
            .find(|x| x.name.eq_ignore_ascii_case(n.trim()))
            .ok_or_else(|| {
                let names: Vec<&str> = all.iter().map(|x| x.name.as_str()).collect();
                format!("no preset {n:?} (the presets: {})", names.join(", "))
            })?;
        o.reference = pr.reference;
        o.dead_ms = pr.dead_ms as f32 as f64;
        o.bars = pr.bars as f32 as f64;
        o.flam_ms = pr.flam_ms as f32 as f64;
        strength = pr.strength as f32;
        swing = pr.swing as f32;
        window = pr.window as f32;
    }
    let mut ref_track = None;
    if let Some(r) = a.get("--reference") {
        if let Some(t) = r.strip_prefix("track:") {
            o.reference = Reference::Track;
            ref_track = Some(track_id(p, t)?);
        } else {
            o.reference = Reference::parse(r)
                .ok_or(format!("--reference {r:?}: grid, local or track:NAME"))?;
        }
    }
    if let Some(t) = a.get("--track") {
        ref_track = Some(track_id(p, t)?);
    }
    if o.reference == Reference::Track && ref_track.is_none() {
        return Err("--reference track:NAME (which track to follow)".into());
    }
    let grid = match a.get("--grid") {
        None => 2.0,
        Some(g) => crate::groove::GRIDS
            .iter()
            .position(|(n, _)| {
                n.eq_ignore_ascii_case(g.trim())
                    || n.replace(' ', "").eq_ignore_ascii_case(g.trim())
            })
            .ok_or(format!("--grid {g:?}: 1/4, 1/8, 1/16, 1/32, 1/8T or 1/16T"))?
            as f32,
    };
    strength = a.num("--strength")?.unwrap_or(strength).clamp(0.0, 100.0);
    swing = a.num("--swing")?.unwrap_or(swing).clamp(0.0, 100.0);
    window = a.num("--window")?.unwrap_or(window).clamp(5.0, 100.0);
    if let Some(v) = a.num("--only-off-by")? {
        o.dead_ms = v.clamp(0.0, 60.0) as f64;
    }
    if let Some(v) = a.num("--groove-bars")? {
        o.bars = v.clamp(1.0, 32.0) as f64;
    }
    if let Some(v) = a.num("--flam-guard")? {
        o.flam_ms = v.clamp(0.0, 120.0) as f64;
    }
    let sens = a.num("--sensitivity")?.unwrap_or(50.0).clamp(0.0, 100.0);
    let xf = a.num("--crossfade")?.unwrap_or(4.0).clamp(1.0, 20.0);
    Ok(Settings {
        source,
        q: qz::quant_from(grid, strength, swing, window, xf, p.sample_rate),
        opts: o,
        sens: sens / 100.0,
        ref_track,
    })
}

fn guide_of(p: &Project, a: &Args, g: &Group) -> Result<usize, String> {
    match a.get("--guide") {
        None => Ok(0),
        Some(n) if n.eq_ignore_ascii_case("all") => Ok(0),
        Some(n) => {
            let id = track_id(p, n)?;
            let name = p.track(id).map(|t| t.name.clone()).unwrap_or_default();
            Ok(g.clips
                .iter()
                .position(|c| c.2 == name)
                .map(|i| i + 1)
                .unwrap_or(0))
        }
    }
}

// ------------------------------------------------------- the commands

/// `nirudaw timing`.
pub fn timing(args: &[String]) -> i32 {
    match timing_run(args) {
        Ok(text) => {
            print!("{text}");
            0
        }
        Err(e) => fail(e),
    }
}

/// A run's clip start (project samples) and its hits with their timing.
type Found = (f64, Vec<(u64, Option<f64>)>);

/// The per section rows: what each run found, by the sections of `p`.
fn rows_of(
    p: &Project,
    tm: &TempoMap,
    found: &[Found],
    spans: &[(f64, f64)],
) -> Vec<(String, qz::Stats)> {
    let (lo, hi) = spans
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), r| (l.min(r.0), h.max(r.1)));
    qz::sections(p, lo, hi)
        .into_iter()
        .map(|s| {
            let errs = found.iter().flat_map(|(s0, v)| {
                v.iter().filter_map(move |(a, e)| {
                    let b = tm.sample_to_beat(*s0 + *a as f64);
                    (b >= s.start && b < s.end).then_some(*e).flatten()
                })
            });
            (s.name.clone(), qz::Stats::of(errs.collect::<Vec<_>>()))
        })
        .collect()
}

fn timing_run(args: &[String]) -> Result<String, String> {
    let a = Args::parse(args)?;
    let (dir, p) = load(&a)?;
    let tracks = track_list(&p, a.get("--tracks").ok_or("--tracks \"A,B,C\"")?)?;
    let s = settings(&p, &a, &tracks)?;
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let gs = groups(&p, &tracks, true);
    let spans = match ranges(&p, &a)? {
        Some(r) => r,
        None => {
            let end = gs
                .iter()
                .map(|g| tm.sample_to_beat(tm.beat_to_sample(g.start) + g.frames as f64))
                .fold(0.0, f64::max);
            vec![(0.0, end)]
        }
    };
    // Each song (or range) on its own, so a long take is read in pieces.
    let cuts: Vec<(f64, f64)> = spans
        .iter()
        .flat_map(|r| {
            qz::sections(&p, r.0, r.1)
                .into_iter()
                .map(|x| (x.start, x.end))
        })
        .collect();
    let mut found = Vec::new();
    for g in &gs {
        for r in &cuts {
            let Some(fr) = frames_in(&tm, g, *r) else {
                continue;
            };
            let run = qz::run(&dir, &p, &g.clips, guide_of(&p, &a, g)?, Some(fr), &s)?;
            let s0 = tm.beat_to_sample(g.start);
            found.push((
                s0,
                run.attacks.into_iter().zip(run.errors).collect::<Vec<_>>(),
            ));
        }
    }
    let rows = rows_of(&p, &tm, &found, &spans);
    let all = qz::Stats::of(
        found
            .iter()
            .flat_map(|(_, v)| v.iter().filter_map(|x| x.1))
            .collect::<Vec<_>>(),
    );
    Ok(format!(
        "{}\nREFERENCE {}: {}\n",
        qz::table(&rows),
        qz::REFERENCES[s.opts.reference.index()],
        all.line()
    ))
}

/// `nirudaw quantize`.
pub fn quantize(args: &[String]) -> i32 {
    match quantize_run(args, true) {
        Ok(text) => {
            print!("{text}");
            0
        }
        Err(e) => fail(e),
    }
}

/// The job for one clip group over frames `frs` (several ranges become
/// one take: each range's hits, and a marker that stays at the end of
/// each range but the last, so what lies between plays as recorded).
fn job_for(
    dir: &Path,
    p: &Project,
    g: &Group,
    guide: usize,
    frs: &[(u64, u64)],
    s: &Settings,
) -> Result<(qz::Job, Vec<(u64, i64)>), String> {
    let mut job: Option<qz::Job> = None;
    let mut moves = Vec::new();
    for (i, fr) in frs.iter().enumerate() {
        let run = qz::run(dir, p, &g.clips, guide, Some(*fr), s)?;
        moves.extend(run.attacks.iter().copied().zip(run.moves.iter().copied()));
        match &mut job {
            None => job = Some(run.job),
            Some(j) => {
                j.span.1 = fr.1;
                j.marks.extend(run.job.marks);
            }
        }
        if i + 1 < frs.len() {
            if let Some(j) = &mut job {
                j.marks.push((fr.1, fr.1));
            }
        }
    }
    job.map(|j| (j, moves)).ok_or("nothing in the range".into())
}

fn quantize_run(args: &[String], check_open: bool) -> Result<String, String> {
    let a = Args::parse(args)?;
    let (dir, mut p) = load(&a)?;
    let tracks = track_list(&p, a.get("--tracks").ok_or("--tracks \"A,B,C\"")?)?;
    let s = settings(&p, &a, &tracks)?;
    let apply = a.has("--apply");
    if apply && check_open {
        refuse_if_open(&dir)?;
    }
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let spans = ranges(&p, &a)?;
    let mut jobs = Vec::new();
    let mut found = Vec::new();
    for g in groups(&p, &tracks, false) {
        let frs: Vec<(u64, u64)> = match &spans {
            None => vec![(0, g.frames)],
            Some(v) => v.iter().filter_map(|r| frames_in(&tm, &g, *r)).collect(),
        };
        if frs.is_empty() {
            continue;
        }
        let guide = guide_of(&p, &a, &g)?;
        let (job, mv) = job_for(&dir, &p, &g, guide, &frs, &s)?;
        let s0 = tm.beat_to_sample(g.start);
        found.push((s0, mv));
        jobs.push(job);
    }
    // What moves, per song.
    let tmr = &tm;
    let all_spans = spans.clone().unwrap_or_else(|| vec![(0.0, f64::MAX / 4.0)]);
    let (lo, hi) = all_spans
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), r| (l.min(r.0), h.max(r.1)));
    let hi = hi.min(
        found
            .iter()
            .flat_map(|(s0, v)| {
                v.iter()
                    .map(move |(a, _)| tmr.sample_to_beat(s0 + *a as f64))
            })
            .fold(0.0, f64::max)
            + 1.0,
    );
    let rate = p.sample_rate as f64 / 1000.0;
    let mut text = String::from(
        "| song | hits | moved | median move | largest move |\n|---|---|---|---|---|\n",
    );
    let mut moved_all = 0;
    for sec in qz::sections(&p, lo, hi) {
        let mv: Vec<i64> = found
            .iter()
            .flat_map(|(s0, v)| {
                v.iter().filter_map(move |(a, m)| {
                    let b = tmr.sample_to_beat(s0 + *a as f64);
                    (b >= sec.start && b < sec.end).then_some(*m)
                })
            })
            .collect();
        let mut nz: Vec<f64> = mv
            .iter()
            .filter(|m| **m != 0)
            .map(|m| (*m as f64 / rate).abs())
            .collect();
        nz.sort_by(|x, y| x.total_cmp(y));
        moved_all += nz.len();
        text.push_str(&format!(
            "| {} | {} | {} | {:.1} ms | {:.1} ms |\n",
            sec.name,
            mv.len(),
            nz.len(),
            nz.get(nz.len() / 2).copied().unwrap_or(0.0),
            nz.last().copied().unwrap_or(0.0)
        ));
    }
    if !apply {
        text.push_str(&format!(
            "\n{moved_all} hits would move on {} tracks (a dry run: --apply renders them)\n",
            tracks.len()
        ));
        return Ok(text);
    }
    let mut ops = Vec::new();
    let mut moved = 0;
    for j in jobs {
        if j.marks.iter().all(|m| m.0 == m.1) {
            continue;
        }
        let job = crate::control::WarpJob {
            what: j.what,
            clips: j.clips,
            guide: j.guide,
            marks: j.marks,
            span: j.span,
            how: j.how,
            xf: j.xf,
            replace: j.replace,
        };
        let (o, m) = crate::control::render_offline(&dir, &p, job, &mut |_| {})?;
        ops.extend(o);
        moved += m;
    }
    if ops.is_empty() {
        text.push_str("\nnothing to move\n");
        return Ok(text);
    }
    crate::ops::apply(&mut p, &crate::ops::Op::Batch { ops })?;
    save_with_version(&dir, &p)?;
    text.push_str(&format!(
        "\n{moved} hits moved; new takes in media/, the recordings stay under TAKES; the project as it was is kept as a version\n"
    ));
    Ok(text)
}

/// `nirudaw tempo-from`.
pub fn tempo_from(args: &[String]) -> i32 {
    match tempo_from_run(args, true) {
        Ok(text) => {
            print!("{text}");
            0
        }
        Err(e) => fail(e),
    }
}

fn tempo_from_run(args: &[String], check_open: bool) -> Result<String, String> {
    use crate::tempofrom as tf;
    let a = Args::parse(args)?;
    let (dir, mut p) = load(&a)?;
    let names = a
        .get("--tracks")
        .or(a.get("--track"))
        .ok_or("--tracks \"A,B,C\" (or --track NAME)")?;
    let tracks = track_list(&p, names)?;
    let mut s = tf::Settings::default();
    if let Some(v) = a.num("--smooth")? {
        s.smooth_bars = v.clamp(0.0, 16.0) as f64;
    }
    if let Some(e) = a.get("--edges") {
        s.edges = match e.to_ascii_lowercase().as_str() {
            "outside" => tf::Edges::Outside,
            "inside" => tf::Edges::Inside,
            o => return Err(format!("--edges {o:?}: outside or inside")),
        };
    }
    if let Some(v) = a.num("--sensitivity")? {
        s.sens = v.clamp(0.0, 100.0) / 100.0;
    }
    let apply = a.has("--apply");
    if apply && check_open {
        refuse_if_open(&dir)?;
    }
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let spans = match ranges(&p, &a)? {
        Some(r) => r,
        None => {
            // The whole of the guide tracks.
            let end = p
                .tracks
                .iter()
                .filter(|t| tracks.contains(&t.id))
                .flat_map(|t| t.clips.iter())
                .filter_map(|c| match &c.data {
                    ClipData::Audio { frames, .. } => {
                        Some(tm.sample_to_beat(tm.beat_to_sample(c.start) + *frames as f64))
                    }
                    _ => None,
                })
                .fold(0.0, f64::max);
            vec![(0.0, end)]
        }
    };
    let (time, found) = tf::run(&dir, &p, &tracks, &spans, &s, &mut |_| {})?;
    let mut text = String::new();
    for f in &found {
        text.push_str(&f.summary(&tm));
        text.push('\n');
    }
    let midi = tf::midi_moved(&p, &time);
    for w in tf::midi_words(&midi) {
        text.push_str(&w);
        text.push('\n');
    }
    if !apply {
        text.push_str("a preview: --apply sets the tempo map (audio keeps its seconds; MIDI, markers, parts and songs keep their bars)\n");
        return Ok(text);
    }
    crate::ops::apply(&mut p, &crate::ops::Op::Retime { time, step: false })?;
    save_with_version(&dir, &p)?;
    text.push_str(
        "the tempo map follows the playing; the project as it was is kept as a version\n",
    );
    Ok(text)
}

#[cfg(test)]
mod tests;

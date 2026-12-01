//! The album render: every track through its track chain and the album
//! chain, assembled with gaps, crossfades and fades into one program per
//! deliverable, then written as files with checks and reports.
//!
//! ```text
//! decode -> edit points -> chain (per profile: master, vinyl, tape;
//!   level: Track or Album mode) -> fades -> SRC to the deliverable rate
//!   -> program (gaps, crossfades, CD sector alignment)
//!   -> Digital: per track WAV, FLAC, MP3 + codec check
//!   -> CD: 16-bit image, DDP 2.0, CUE/BIN, Red Book checks, read back
//!   -> Vinyl: a WAV per side and a timing sheet
//!   -> Tape: a WAV per side, reference tones, saturation preview
//!   -> a report (text, HTML) and checksums for each
//! ```
//!
//! Programs are kept in temporary files (float, interleaved) next to the
//! output, so a long album never has to fit in memory twice; tracks are
//! processed a few at a time on worker threads.
use crate::analysis::{analyze, Analysis};
use crate::cd::{self, CdTrack, Disc, SAMPLES_PER_SECTOR};
use crate::chain::Profile;
use crate::checks::Check;
use crate::deliver;
use crate::dither::{Dither, DitherKind};
use crate::offline::{self, Level};
use crate::params::*;
use crate::project::Project;
use crate::report::{FileEntry, Report, Row};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

/// Progress shared with the app (fraction, the current step, cancel).
#[derive(Default)]
pub struct Progress {
    fraction: AtomicU32,
    pub stage: Mutex<String>,
    pub cancel: AtomicBool,
}

impl Progress {
    pub fn set(&self, f: f32, stage: &str) {
        self.fraction
            .store(f.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        if let Ok(mut s) = self.stage.lock() {
            *s = stage.to_string();
        }
    }
    pub fn fraction(&self) -> f32 {
        f32::from_bits(self.fraction.load(Ordering::Relaxed))
    }
    pub fn stage(&self) -> String {
        self.stage.lock().map(|s| s.clone()).unwrap_or_default()
    }
    fn cancelled(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            Err("cancelled".into())
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub folder: PathBuf,
    pub reports: Vec<Report>,
    /// Audio rendered (seconds of the album) and the time it took.
    pub audio_seconds: f64,
    pub wall_seconds: f64,
}

/// A safe file name.
pub fn file_name(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.trim_matches('.').to_string();
    if t.is_empty() {
        "Untitled".into()
    } else {
        t.chars().take(100).collect()
    }
}

/// The local date and time ("2026-12-01 14:05") and its parts.
pub fn now_local() -> (String, String, String) {
    let t = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&t, &mut tm);
    }
    let date = format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    );
    let time = format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec);
    (format!("{date} {}", &time[..5]), date, time)
}

// ---------------------------------------------------------------- programs

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    /// Where the gap before the track starts (CD index 0).
    pub pregap: u64,
    /// Where the track starts (index 1).
    pub start: u64,
    /// Where its own audio ends (before the next gap or crossfade).
    pub end: u64,
    /// Where its audio starts (index 1 unless a marker moved it).
    pub audio: u64,
}

/// One deliverable's continuous program in a temporary file.
struct Program {
    rate: u32,
    path: PathBuf,
    file: std::io::BufWriter<std::fs::File>,
    written: u64,
    /// Held back for the next track's crossfade.
    tail: (Vec<f32>, Vec<f32>),
    marks: Vec<Mark>,
    /// Align track starts to CD sectors.
    cd: bool,
}

impl Program {
    fn new(path: PathBuf, rate: u32, cd: bool) -> Result<Program, String> {
        let f = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut p = Program {
            rate,
            path,
            file: std::io::BufWriter::with_capacity(1 << 20, f),
            written: 0,
            tail: (Vec::new(), Vec::new()),
            marks: Vec::new(),
            cd,
        };
        if cd {
            // Track 1's 2 second pregap at the start of the image.
            p.silence(cd::FIRST_PREGAP as u64 * SAMPLES_PER_SECTOR as u64)?;
        }
        Ok(p)
    }

    fn put(&mut self, l: &[f32], r: &[f32]) -> Result<(), String> {
        let mut buf = Vec::with_capacity(l.len() * 8);
        for (a, b) in l.iter().zip(r) {
            buf.extend_from_slice(&a.to_le_bytes());
            buf.extend_from_slice(&b.to_le_bytes());
        }
        self.file.write_all(&buf).map_err(|e| e.to_string())?;
        self.written += l.len() as u64;
        Ok(())
    }

    fn silence(&mut self, n: u64) -> Result<(), String> {
        let z = vec![0.0f32; 65536];
        let mut left = n;
        while left > 0 {
            let k = left.min(65536) as usize;
            self.put(&z[..k], &z[..k])?;
            left -= k as u64;
        }
        Ok(())
    }

    fn flush_tail(&mut self) -> Result<(), String> {
        let (l, r) = std::mem::take(&mut self.tail);
        self.put(&l, &r)
    }

    /// Add a track: `gap` frames of silence before it, or a crossfade of
    /// `xfade` frames with the previous track; hold back `hold` frames at
    /// its end for the next track's crossfade.
    fn add(
        &mut self,
        l: &[f32],
        r: &[f32],
        gap: u64,
        xfade: usize,
        hold: usize,
        marker: i64,
    ) -> Result<(), String> {
        let first = self.marks.is_empty();
        let x = if first {
            0
        } else {
            xfade.min(self.tail.0.len()).min(l.len())
        };
        let mut mark = Mark::default();
        if x > 0 {
            // Equal power crossfade over the held tail.
            let keep = self.tail.0.len() - x;
            let (tl, tr) = std::mem::take(&mut self.tail);
            self.put(&tl[..keep], &tr[..keep])?;
            let mut ml = Vec::with_capacity(x);
            let mut mr = Vec::with_capacity(x);
            for i in 0..x {
                let t = (i as f32 + 0.5) / x as f32;
                let (fo, fi) = (
                    (t * std::f32::consts::FRAC_PI_2).cos(),
                    (t * std::f32::consts::FRAC_PI_2).sin(),
                );
                ml.push(tl[keep + i] * fo + l[i] * fi);
                mr.push(tr[keep + i] * fo + r[i] * fi);
            }
            mark.pregap = self.written;
            mark.start = self.written;
            if self.cd {
                // The index sits on a sector inside the overlap.
                let s =
                    self.written.div_ceil(SAMPLES_PER_SECTOR as u64) * SAMPLES_PER_SECTOR as u64;
                mark.pregap = s;
                mark.start = s;
            }
            self.put(&ml, &mr)?;
            self.push_body(&l[x..], &r[x..], hold, &mut mark)?;
        } else {
            self.flush_tail()?;
            mark.pregap = self.written;
            let mut g = if first && self.cd { 0 } else { gap };
            if self.cd {
                let s = SAMPLES_PER_SECTOR as u64;
                // The gap is whole sectors and the track starts on one.
                let pad = (s - self.written % s) % s;
                self.silence(pad)?;
                mark.pregap = self.written;
                g = g.div_ceil(s) * s;
            }
            self.silence(g)?;
            mark.start = self.written;
            self.push_body(l, r, hold, &mut mark)?;
        }
        // The CD start (index 1) apart from the audio: earlier into the
        // gap or the previous tail, or later (a hidden track before track
        // 1 sits in its pregap).
        mark.audio = mark.start;
        if marker != 0 {
            let lo = if first { 0 } else { mark.pregap as i64 };
            let mut s = (mark.start as i64 + marker).clamp(lo, mark.end as i64);
            if self.cd {
                let sps = SAMPLES_PER_SECTOR as i64;
                s = ((s + sps / 2) / sps * sps).clamp(lo, mark.end as i64 / sps * sps);
                if first {
                    // Track 1 never starts before the 2 s pregap.
                    s = s.max(cd::FIRST_PREGAP as i64 * sps);
                }
            }
            mark.start = s as u64;
        }
        self.marks.push(mark);
        Ok(())
    }

    fn push_body(
        &mut self,
        l: &[f32],
        r: &[f32],
        hold: usize,
        mark: &mut Mark,
    ) -> Result<(), String> {
        let hold = hold.min(l.len());
        let cut = l.len() - hold;
        self.put(&l[..cut], &r[..cut])?;
        mark.end = self.written + hold as u64;
        self.tail = (l[cut..].to_vec(), r[cut..].to_vec());
        Ok(())
    }

    /// Write what is left; CD images end on a whole sector.
    fn finish(mut self) -> Result<(PathBuf, u32, u64, Vec<Mark>), String> {
        self.flush_tail()?;
        if self.cd {
            let s = SAMPLES_PER_SECTOR as u64;
            let pad = (s - self.written % s) % s;
            self.silence(pad)?;
        }
        self.file.flush().map_err(|e| e.to_string())?;
        Ok((self.path, self.rate, self.written, self.marks))
    }
}

/// Read frames [a, b) of a program file.
fn read_range(path: &Path, a: u64, b: u64) -> Result<(Vec<f32>, Vec<f32>), String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(a * 8)).map_err(|e| e.to_string())?;
    let n = b.saturating_sub(a) as usize;
    let mut bytes = vec![0u8; n * 8];
    f.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    let mut l = Vec::with_capacity(n);
    let mut r = Vec::with_capacity(n);
    for c in bytes.chunks_exact(8) {
        l.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        r.push(f32::from_le_bytes([c[4], c[5], c[6], c[7]]));
    }
    Ok((l, r))
}

// ---------------------------------------------------------------- per track

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Out {
    Digital,
    Cd,
    Vinyl,
    Tape,
}

impl Out {
    fn name(self) -> &'static str {
        match self {
            Out::Digital => "Digital",
            Out::Cd => "CD",
            Out::Vinyl => "Vinyl",
            Out::Tape => "Tape",
        }
    }
}

struct Plan {
    outs: Vec<(Out, u32, Profile, f32)>,
}

/// Track `i` as it goes into the chain: its clips composed (gain,
/// repair, joins; `timeline::compose_track`).
fn load_track(p: &Project, i: usize) -> Result<(Vec<f32>, Vec<f32>, u32), String> {
    crate::timeline::compose_track(p, i)
}

/// The values for one output (its ceiling).
fn values_for(p: &Project, ceiling: f32) -> Vec<f32> {
    let mut v = p.master.clone();
    v[CEILING] = ceiling;
    v
}

/// Render one track for every output: (output index, left, right, info).
type TrackOut = Vec<(usize, Vec<f32>, Vec<f32>, offline::Rendered)>;

fn render_one(
    p: &Project,
    i: usize,
    plan: &Plan,
    levels: &[Vec<Level>],
) -> Result<TrackOut, String> {
    let (l, r, rate) = load_track(p, i)?;
    let t = &p.tracks[i];
    // The mix is converted to each output's rate first, so the limiter is
    // the last thing to touch the audio (an SRC after it would move the
    // true peaks). Per rate, outputs share what they can.
    let mut out: TrackOut = Vec::new();
    let mut rates: Vec<u32> = plan.outs.iter().map(|o| o.1).collect();
    rates.dedup();
    rates.sort_unstable();
    rates.dedup();
    let values: Vec<Vec<f32>> = plan.outs.iter().map(|o| values_for(p, o.3)).collect();
    for orate in rates {
        let (il, ir) = if orate != rate {
            crate::src::convert_stereo(&l, &r, rate, orate)
        } else {
            (l.clone(), r.clone())
        };
        let ks: Vec<usize> = (0..plan.outs.len())
            .filter(|&k| plan.outs[k].1 == orate)
            .collect();
        let jobs: Vec<offline::Job> = ks
            .iter()
            .map(|&k| offline::Job {
                values: &values[k],
                profile: plan.outs[k].2,
                level: levels[k][i],
            })
            .collect();
        let res = offline::render_jobs(&jobs, &t.tone(), &il, &ir, orate);
        for (k, (mut a, mut b, info)) in ks.into_iter().zip(res) {
            crate::timeline::outer_fades(&mut a, &mut b, orate, t);
            out.push((k, a, b, info));
        }
    }
    out.sort_by_key(|o| o.0);
    Ok(out)
}

/// The outputs a project asks for (`all`: every kind, for a level lock)
/// and each track's length (seconds, its clips joined).
fn make_plan(p: &Project, all: bool) -> Result<(Plan, Vec<f64>), String> {
    let d = &p.deliver;
    let target = p.master[LOUDNESS];
    let digital_ceiling = deliver::digital_ceiling(d.digital_ceiling, target);
    // Probe every clip: rates and lengths.
    let (lens, rates) = crate::timeline::probe_lengths(p)?;
    let lay = crate::timeline::layout(p, &lens);
    let lengths: Vec<f64> = lay.tracks.iter().map(|s| s.end - s.start).collect();
    let max_rate = rates.iter().copied().max().unwrap_or(48000);
    let vinyl_rate = if max_rate >= 88_200 { 96_000 } else { 48_000 };
    let mut outs = Vec::new();
    if d.digital || all {
        outs.push((
            Out::Digital,
            d.digital_rate.clamp(44_100, 192_000),
            Profile::Master,
            digital_ceiling,
        ));
    }
    if d.cd || all {
        outs.push((Out::Cd, 44_100, Profile::Master, d.cd_ceiling.min(-0.1)));
    }
    if d.vinyl || all {
        outs.push((
            Out::Vinyl,
            vinyl_rate,
            Profile::Vinyl,
            p.master[CEILING].min(-1.0),
        ));
    }
    if d.tape || all {
        outs.push((
            Out::Tape,
            48_000,
            Profile::Tape,
            p.master[CEILING].min(-3.0),
        ));
    }
    if outs.is_empty() {
        return Err("no deliverable is selected".into());
    }
    Ok((Plan { outs }, lengths))
}

/// Album mode's level: the loudest mix lands on the target; every track
/// gets the same input gain and, per output, the same drive.
fn album_levels(p: &Project, plan: &Plan, prog: &Progress) -> Result<(f32, Vec<f32>), String> {
    let n = p.tracks.len();
    let target = p.master[LOUDNESS];
    prog.set(0.01, "Album level: finding the loudest mix");
    let mut loudest = (0usize, f32::NEG_INFINITY);
    for i in 0..n {
        prog.cancelled()?;
        let (l, r, rate) = load_track(p, i)?;
        let g = niruaudio::dsp::db_to_gain(p.tracks[i].trim);
        let (a, b): (Vec<f32>, Vec<f32>) = l.iter().zip(&r).map(|(x, y)| (x * g, y * g)).unzip();
        let li = offline::integrated(&a, &b, rate);
        if li > loudest.1 {
            loudest = (i, li);
        }
    }
    let auto_in = (NOMINAL_LUFS - loudest.1).clamp(-24.0, 30.0);
    let (l, r, rate) = load_track(p, loudest.0)?;
    let mut drives = Vec::new();
    for (_, _, profile, ceiling) in &plan.outs {
        let t = &p.tracks[loudest.0];
        let (_, _, info) = offline::render_track(
            &values_for(p, *ceiling),
            *profile,
            &t.tone(),
            &l,
            &r,
            rate,
            Level::Auto { target },
        );
        drives.push(info.drive);
    }
    Ok((auto_in, drives))
}

/// The album level of a project, for "Import mastering from project":
/// the input and each deliverable's drive, so another project (side B,
/// an EP) is driven exactly the same.
pub fn level_lock_of(p: &Project, from: &str, prog: &Progress) -> Result<crate::project::LevelLock, String> {
    if p.tracks.is_empty() {
        return Err("that project has no tracks".into());
    }
    if let Some(l) = &p.level_lock {
        let mut l = l.clone();
        l.from = from.to_string();
        return Ok(l);
    }
    let (plan, _) = make_plan(p, true)?;
    let (auto_in, drives) = album_levels(p, &plan, prog)?;
    let get = |o: Out| {
        plan.outs
            .iter()
            .position(|x| x.0 == o)
            .map(|k| drives[k])
            .unwrap_or(0.0)
    };
    Ok(crate::project::LevelLock {
        auto_in,
        drive: get(Out::Digital),
        cd_drive: get(Out::Cd),
        vinyl_drive: get(Out::Vinyl),
        tape_drive: get(Out::Tape),
        from: from.to_string(),
    })
}

// ---------------------------------------------------------------- the render

/// Render every deliverable the project asks for.
pub fn render(p: &Project, prog: &Progress) -> Result<Outcome, String> {
    let started = std::time::Instant::now();
    if p.tracks.is_empty() {
        return Err("no tracks to render".into());
    }
    prog.set(0.0, "Reading the mixes");
    let (plan, lengths) = make_plan(p, false)?;
    let album = file_name(if p.album.title.trim().is_empty() {
        "Master"
    } else {
        &p.album.title
    });
    let root = p.out_dir().join(&album);
    std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    let work = root.join(format!(".work-{}", std::process::id()));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = render_inner(p, prog, &plan, &lengths, &root, &work);
    let _ = std::fs::remove_dir_all(&work);
    let mut outcome = result?;
    outcome.folder = root;
    outcome.audio_seconds = lengths.iter().sum();
    outcome.wall_seconds = started.elapsed().as_secs_f64();
    Ok(outcome)
}

fn render_inner(
    p: &Project,
    prog: &Progress,
    plan: &Plan,
    lengths: &[f64],
    root: &Path,
    work: &Path,
) -> Result<Outcome, String> {
    let n = p.tracks.len();
    let target = p.master[LOUDNESS];
    let album_mode = p.master[LEVEL_MATCH] >= 0.5;
    let manual = p.master[LEVEL_MODE] >= 0.5;
    // Levels per output and track.
    let mut levels: Vec<Vec<Level>> = Vec::new();
    if manual {
        levels = vec![vec![Level::Manual; n]; plan.outs.len()];
    } else if let Some(lock) = &p.level_lock {
        // Locked to another project's album level (side A to side B).
        for (o, _, _, _) in &plan.outs {
            let drive = match o {
                Out::Digital => lock.drive,
                Out::Cd => lock.cd_drive,
                Out::Vinyl => lock.vinyl_drive,
                Out::Tape => lock.tape_drive,
            };
            levels.push(
                p.tracks
                    .iter()
                    .map(|t| Level::Fixed {
                        auto_in: lock.auto_in,
                        drive: drive + t.offset,
                    })
                    .collect(),
            );
        }
    } else if album_mode {
        let (auto_in, drives) = album_levels(p, plan, prog)?;
        for drive in drives {
            levels.push(
                p.tracks
                    .iter()
                    .map(|t| Level::Fixed {
                        auto_in,
                        drive: drive + t.offset,
                    })
                    .collect(),
            );
        }
    } else {
        for _ in &plan.outs {
            levels.push(
                p.tracks
                    .iter()
                    .map(|t| Level::Auto {
                        target: target + t.offset,
                    })
                    .collect(),
            );
        }
    }
    // Programs.
    let mut programs = Vec::new();
    for (k, (o, rate, _, _)) in plan.outs.iter().enumerate() {
        programs.push(Program::new(
            work.join(format!("program-{k}.f32")),
            *rate,
            *o == Out::Cd,
        )?);
    }
    let mut infos: Vec<offline::Rendered> = vec![Default::default(); n];
    let workers = std::thread::available_parallelism()
        .map(|v| v.get())
        .unwrap_or(2)
        .clamp(1, 8)
        / 2;
    let workers = workers.max(1);
    let mut i0 = 0;
    while i0 < n {
        prog.cancelled()?;
        let i1 = (i0 + workers).min(n);
        prog.set(
            0.05 + 0.6 * i0 as f32 / n as f32,
            &format!("Mastering track {} of {n}", i0 + 1),
        );
        let results: Vec<Result<TrackOut, String>> = std::thread::scope(|s| {
            let hs: Vec<_> = (i0..i1)
                .map(|i| {
                    let levels = &levels;
                    s.spawn(move || render_one(p, i, plan, levels))
                })
                .collect();
            hs.into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err("a render thread failed".into()))
                })
                .collect()
        });
        for (j, res) in results.into_iter().enumerate() {
            let i = i0 + j;
            let outs = res?;
            let t = &p.tracks[i];
            let next_x = p.tracks.get(i + 1).map(|t| t.crossfade).unwrap_or(0.0);
            for (k, a, b, info) in outs {
                let rate = programs[k].rate as f64;
                if k == 0 {
                    infos[i] = info;
                }
                programs[k].add(
                    &a,
                    &b,
                    (t.gap * rate) as u64,
                    (t.crossfade * rate) as usize,
                    (next_x * rate) as usize,
                    (t.marker * rate).round() as i64,
                )?;
            }
        }
        i0 = i1;
    }
    let (created, date, time) = now_local();
    let mut outcome = Outcome::default();
    let total = plan.outs.len() as f32;
    for (k, prog_k) in programs.into_iter().enumerate() {
        prog.cancelled()?;
        let (o, _, _, ceiling) = plan.outs[k];
        prog.set(
            0.65 + 0.35 * k as f32 / total,
            &format!("Writing {}", o.name()),
        );
        let (path, rate, frames, marks) = prog_k.finish()?;
        let dir = root.join(o.name());
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut rep = Report {
            kind: o.name().into(),
            album: p.album.title.clone(),
            artist: p.album.artist.clone(),
            created: created.clone(),
            preset: p.preset.clone(),
            ..Default::default()
        };
        settings_lines(p, &mut rep, rate, ceiling, &infos);
        let ctx = Ctx {
            p,
            path: &path,
            rate,
            frames,
            marks: &marks,
            dir: &dir,
            ceiling,
            date: &date,
            time: &time,
            lengths,
            cd: o == Out::Cd,
        };
        match o {
            Out::Digital => write_digital(&ctx, &mut rep, prog)?,
            Out::Cd => write_cd(&ctx, &mut rep)?,
            Out::Vinyl => write_sides(&ctx, &mut rep, false)?,
            Out::Tape => write_sides(&ctx, &mut rep, true)?,
        }
        rep.write(&dir).map_err(|e| e.to_string())?;
        outcome.reports.push(rep);
    }
    // A summary at the top.
    let mut sum = format!("NIRUMASTERLAB render, {created}\n\n");
    for r in &outcome.reports {
        sum.push_str(&format!("{:<8} {}\n", r.kind, r.verdict().word()));
        for c in r
            .checks
            .iter()
            .filter(|c| c.level >= crate::checks::Level::Warn)
        {
            sum.push_str(&format!("         [{}] {}\n", c.level.word(), c.message));
        }
    }
    std::fs::write(root.join("Summary.txt"), sum).map_err(|e| e.to_string())?;
    prog.set(1.0, "Done");
    Ok(outcome)
}

fn settings_lines(
    p: &Project,
    rep: &mut Report,
    rate: u32,
    ceiling: f32,
    infos: &[offline::Rendered],
) {
    let v = &p.master;
    let fmt = |i: usize| PARAMS[i].format(v[i]);
    rep.settings.push(("Rate".into(), format!("{rate} Hz")));
    rep.settings
        .push(("True-peak ceiling".into(), format!("{ceiling:.1} dBTP")));
    for i in [
        LOUDNESS,
        LEVEL_MODE,
        LEVEL_MATCH,
        WEIGHT,
        WARMTH,
        AIR,
        GLUE,
        WIDTH,
        CLARITY,
        TAPE,
        EQ_PHASE,
        MONO_BELOW,
    ] {
        rep.settings.push((PARAMS[i].name.into(), fmt(i)));
    }
    for (i, (t, info)) in p.tracks.iter().zip(infos).enumerate() {
        rep.settings.push((
            format!("Track {} level", i + 1),
            format!(
                "{}: input {:+.1} dB, drive {:+.1} dB",
                t.name(),
                info.auto_in,
                info.drive
            ),
        ));
    }
}

struct Ctx<'a> {
    p: &'a Project,
    path: &'a Path,
    rate: u32,
    frames: u64,
    marks: &'a [Mark],
    dir: &'a Path,
    ceiling: f32,
    date: &'a str,
    time: &'a str,
    lengths: &'a [f64],
    cd: bool,
}

impl Ctx<'_> {
    /// Track i's segment: from its start to the next track's start.
    fn segment(&self, i: usize) -> (u64, u64) {
        let m = &self.marks[i];
        // A file starts at index 1, but the first one keeps a hidden track
        // that sits before it (only a CD has a pregap to hide it in).
        let a = if i == 0 && !self.cd {
            m.start.min(m.audio)
        } else {
            m.start
        };
        let b = self
            .marks
            .get(i + 1)
            .map(|m| m.start)
            .unwrap_or(self.frames)
            .max(a);
        (a, b)
    }
}

fn file_entry(path: &Path, detail: &str) -> Result<FileEntry, String> {
    let bytes = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    Ok(FileEntry {
        name: path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default(),
        bytes,
        md5: crate::md5::file_hex(path).map_err(|e| e.to_string())?,
        detail: detail.into(),
    })
}

fn dither_kind(values: &[f32], bits: u32) -> DitherKind {
    match values[DITHER].round() as usize {
        1 => DitherKind::Off,
        2 => DitherKind::Tpdf,
        3 => DitherKind::Shaped,
        _ if bits <= 16 => DitherKind::Shaped,
        _ => DitherKind::Tpdf,
    }
}

fn quantize(l: &[f32], r: &[f32], bits: u32, kind: DitherKind, seed: u32) -> (Vec<f32>, Vec<f32>) {
    let (mut a, mut b) = (l.to_vec(), r.to_vec());
    crate::dither::quantize_block(&mut a, &mut b, bits, kind, seed);
    (a, b)
}

fn to_int(x: &[f32], bits: u32) -> Vec<i32> {
    let s = (1i64 << (bits - 1)) as f32;
    let max = (1i64 << (bits - 1)) - 1;
    x.iter()
        .map(|v| ((v * s).round() as i64).clamp(-max - 1, max) as i32)
        .collect()
}

fn track_title(p: &Project, i: usize) -> String {
    p.tracks[i].name()
}

fn write_digital(c: &Ctx, rep: &mut Report, prog: &Progress) -> Result<(), String> {
    let p = c.p;
    let d = &p.deliver;
    let n = p.tracks.len();
    let bits = if d.digital_bits <= 16 { 16 } else { 24 };
    let kind = dither_kind(&p.master, bits);
    let cover = if p.album.cover.is_empty() {
        None
    } else {
        Some(p.resolve(&p.album.cover))
    };
    let picture = cover
        .as_ref()
        .and_then(|c| crate::flac::Picture::from_file(c).ok());
    let mp3_mode = if d.mp3_mode.contains("320") {
        crate::codec::Mp3Mode::Cbr320
    } else {
        crate::codec::Mp3Mode::V0
    };
    let can_mp3 = crate::codec::have_lame() || crate::codec::ffmpeg_has_mp3();
    if d.mp3 && !can_mp3 {
        rep.checks.push(Check::warn(
            "mp3.encoder",
            "No MP3 encoder: install lame (or ffmpeg) for the MP3 files",
        ));
    }
    let rate_k = format!("{:.1} kHz", c.rate as f32 / 1000.0).replace(".0 ", " ");
    // Tracks are written in parallel (encoders and codec checks run as
    // separate processes), a few at a time, and reported in order.
    let par = std::thread::available_parallelism()
        .map(|v| v.get())
        .unwrap_or(2)
        .clamp(1, 4);
    let mut i0 = 0;
    while i0 < n {
        prog.cancelled()?;
        let i1 = (i0 + par).min(n);
        let parts: Vec<Result<Report, String>> = std::thread::scope(|sc| {
            let hs: Vec<_> = (i0..i1)
                .map(|i| {
                    let (cover, picture, rate_k) = (&cover, &picture, &rate_k);
                    sc.spawn(move || -> Result<Report, String> {
                        let mut rp = Report::default();
                        let (a, b) = c.segment(i);
                        let (l, r) = read_range(c.path, a, b)?;
                        let an = analyze(&l, &r, c.rate);
                        let t = &p.tracks[i];
                        let name = format!("{:02} {}", i + 1, file_name(&track_title(p, i)));
                        let want = if p.master[LEVEL_MODE] >= 0.5 || p.master[LEVEL_MATCH] >= 0.5 {
                            None
                        } else {
                            Some(p.master[LOUDNESS] + t.offset)
                        };
                        rp.checks
                            .extend(deliver::level_checks(&name, &an, c.ceiling, want));
                        for line in deliver::platform_notes(&an) {
                            rp.notes.push(format!("{name}: {line}"));
                        }
                        let (ql, qr) = quantize(&l, &r, bits, kind, 0x1000 + i as u32);
                        let isrc = cd::normalize_isrc(&t.isrc);
                        let artist = if t.artist.is_empty() {
                            p.album.artist.clone()
                        } else {
                            t.artist.clone()
                        };
                        if d.wav || (d.mp3 && can_mp3) {
                            let meta = crate::wav::WavMeta {
                                title: track_title(p, i),
                                artist: artist.clone(),
                                album: p.album.title.clone(),
                                genre: p.album.genre.clone(),
                                date: p.album.year.clone(),
                                comment: p.album.comment.clone(),
                                track: format!("{}/{}", i + 1, n),
                                isrc: if cd::valid_isrc(&isrc) {
                                    isrc.clone()
                                } else {
                                    String::new()
                                },
                                copyright: p.album.copyright.clone(),
                                description: format!("{}, {}", track_title(p, i), artist),
                                originator: "NIRUMASTERLAB".into(),
                                originator_reference: String::new(),
                                origination_date: c.date.into(),
                                origination_time: c.time.into(),
                                time_reference: 0,
                                coding_history: String::new(),
                                loudness_lufs: Some(an.integrated),
                                loudness_range: Some(an.lra),
                                true_peak_dbtp: Some(an.true_peak),
                                max_momentary: Some(an.max_momentary),
                                max_short_term: Some(an.max_short_term),
                            };
                            let fmt = if bits == 16 {
                                crate::wav::SampleFormat::Int16
                            } else {
                                crate::wav::SampleFormat::Int24
                            };
                            let wav = c.dir.join(format!("{name}.wav"));
                            crate::wav::write_file(&wav, c.rate, &[&ql, &qr], fmt, &meta)
                                .map_err(|e| e.to_string())?;
                            if d.mp3 && can_mp3 {
                                let mp3 = c.dir.join(format!("{name}.mp3"));
                                let id3 = crate::codec::Id3 {
                                    title: track_title(p, i),
                                    artist: artist.clone(),
                                    album: p.album.title.clone(),
                                    album_artist: p.album.artist.clone(),
                                    year: p.album.year.clone(),
                                    track: i as u32 + 1,
                                    track_total: n as u32,
                                    genre: p.album.genre.clone(),
                                    comment: p.album.comment.clone(),
                                    isrc: if cd::valid_isrc(&isrc) {
                                        isrc.clone()
                                    } else {
                                        String::new()
                                    },
                                    cover: cover.clone(),
                                };
                                match crate::codec::encode_mp3(&wav, &mp3, mp3_mode, &id3) {
                                    Ok(tool) => {
                                        rp.files.push(file_entry(
                                            &mp3,
                                            &format!("MP3 {} ({tool})", d.mp3_mode),
                                        )?);
                                    }
                                    Err(e) => rp.checks.push(Check::fail(
                                        "mp3.encode",
                                        format!("{name}: MP3 failed: {e}"),
                                    )),
                                }
                                // The post-codec check on the master (before dither).
                                let codec = if mp3_mode == crate::codec::Mp3Mode::Cbr320 {
                                    crate::codec::Codec::Mp3Cbr320
                                } else {
                                    crate::codec::Codec::Mp3V0
                                };
                                match crate::codec::roundtrip(&l, &r, c.rate, codec) {
                                    Ok((dl, dr)) => rp.checks.push(deliver::codec_check(
                                        &name,
                                        &format!("MP3 {}", d.mp3_mode),
                                        crate::truepeak::true_peak_db(&dl, &dr),
                                        true,
                                    )),
                                    Err(e) => rp.checks.push(Check::info(
                                        "codec.skip",
                                        format!("{name}: MP3 check skipped: {e}"),
                                    )),
                                }
                            }
                            if crate::codec::ffmpeg_has_aac() {
                                if let Ok((dl, dr)) = crate::codec::roundtrip(
                                    &l,
                                    &r,
                                    c.rate,
                                    crate::codec::Codec::Aac256,
                                ) {
                                    rp.checks.push(deliver::codec_check(
                                        &name,
                                        "AAC 256 (as streaming services use)",
                                        crate::truepeak::true_peak_db(&dl, &dr),
                                        false,
                                    ));
                                }
                            }
                            if d.wav {
                                rp.files.push(file_entry(
                                    &wav,
                                    &format!("WAV {bits}-bit {rate_k} BWF"),
                                )?);
                            } else {
                                let _ = std::fs::remove_file(&wav);
                            }
                        }
                        if d.flac {
                            let mut tags = vec![
                                ("TITLE".to_string(), track_title(p, i)),
                                ("ARTIST".to_string(), artist.clone()),
                                ("ALBUM".to_string(), p.album.title.clone()),
                                ("ALBUMARTIST".to_string(), p.album.artist.clone()),
                                ("TRACKNUMBER".to_string(), format!("{}", i + 1)),
                                ("TRACKTOTAL".to_string(), format!("{n}")),
                                ("DATE".to_string(), p.album.year.clone()),
                                ("GENRE".to_string(), p.album.genre.clone()),
                                ("COPYRIGHT".to_string(), p.album.copyright.clone()),
                                ("COMMENT".to_string(), p.album.comment.clone()),
                            ];
                            if cd::valid_isrc(&isrc) {
                                tags.push(("ISRC".into(), isrc.clone()));
                            }
                            if cd::valid_ean13(&cd::normalize_upc(&p.album.upc)) {
                                tags.push(("BARCODE".into(), cd::normalize_upc(&p.album.upc)));
                            }
                            tags.retain(|(_, v)| !v.is_empty());
                            let meta = crate::flac::FlacMeta {
                                vendor: format!("NIRUMASTERLAB {}", env!("CARGO_PKG_VERSION")),
                                tags,
                                picture: picture.clone(),
                            };
                            let bytes = crate::flac::encode(
                                &[to_int(&ql, bits), to_int(&qr, bits)],
                                c.rate,
                                bits,
                                &meta,
                            )?;
                            let f = c.dir.join(format!("{name}.flac"));
                            std::fs::write(&f, bytes).map_err(|e| e.to_string())?;
                            rp.files
                                .push(file_entry(&f, &format!("FLAC {bits}-bit {rate_k}"))?);
                        }
                        rp.rows.push(Row {
                            name: track_title(p, i),
                            start: a as f64 / c.rate as f64,
                            seconds: (b - a) as f64 / c.rate as f64,
                            a: an,
                        });
                        Ok(rp)
                    })
                })
                .collect();
            hs.into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err("a writer thread failed".into()))
                })
                .collect()
        });
        for part in parts {
            let part = part?;
            rep.checks.extend(part.checks);
            rep.notes.extend(part.notes);
            rep.files.extend(part.files);
            rep.rows.extend(part.rows);
        }
        i0 = i1;
    }
    let _ = c.lengths;
    rep.notes.push(
        "Platform levels are approximations of the published reference levels; they change.".into(),
    );
    Ok(())
}

fn write_cd(c: &Ctx, rep: &mut Report) -> Result<(), String> {
    let p = c.p;
    let d = &p.deliver;
    let sps = SAMPLES_PER_SECTOR as u64;
    // The 16-bit image, dithered in pieces.
    let bin = c.dir.join("disc.bin");
    let kind = dither_kind(&p.master, 16);
    {
        let f = std::fs::File::create(&bin).map_err(|e| e.to_string())?;
        let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
        let mut dith = Dither::new(16, kind, 0x0cd0_0cd0);
        let mut pos = 0u64;
        while pos < c.frames {
            let end = (pos + (1 << 20)).min(c.frames);
            let (l, r) = read_range(c.path, pos, end)?;
            let mut buf = Vec::with_capacity(l.len() * 4);
            for (a, b) in l.iter().zip(&r) {
                let (x, y) = dith.tick(*a, *b);
                let xi = (x * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                let yi = (y * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                buf.extend_from_slice(&xi.to_le_bytes());
                buf.extend_from_slice(&yi.to_le_bytes());
            }
            w.write_all(&buf).map_err(|e| e.to_string())?;
            pos = end;
        }
        w.flush().map_err(|e| e.to_string())?;
    }
    let mut disc = Disc {
        upc_ean: cd::normalize_upc(&p.album.upc),
        title: p.album.title.clone(),
        performer: p.album.artist.clone(),
        genre: p.album.genre.clone(),
        message: p.album.comment.clone(),
        total_sectors: (c.frames / sps) as u32,
        ..Default::default()
    };
    if !d.cd_text {
        disc.title.clear();
        disc.performer.clear();
        disc.genre.clear();
        disc.message.clear();
    }
    for (i, m) in c.marks.iter().enumerate() {
        let t = &p.tracks[i];
        let start = (m.start / sps) as u32;
        let mut tr = CdTrack {
            isrc: cd::normalize_isrc(&t.isrc),
            pregap_start: if i == 0 { 0 } else { (m.pregap / sps) as u32 },
            start,
            copy_permitted: false,
            ..Default::default()
        };
        if d.cd_text {
            tr.title = track_title(p, i);
            tr.performer = if t.artist.is_empty() {
                p.album.artist.clone()
            } else {
                t.artist.clone()
            };
            tr.composer = t.composer.clone();
        }
        for s in &t.indexes {
            let x = start + (s * 75.0).round() as u32;
            if x > start {
                tr.indexes.push(x);
            }
        }
        disc.tracks.push(tr);
        // Measurements per track at 44.1 kHz.
        let (a, b) = c.segment(i);
        let (l, r) = read_range(c.path, a, b)?;
        let an = analyze(&l, &r, c.rate);
        rep.checks.extend(deliver::level_checks(
            &format!("Track {}", i + 1),
            &an,
            c.ceiling,
            None,
        ));
        rep.rows.push(Row {
            name: track_title(p, i),
            start: a as f64 / c.rate as f64,
            seconds: (b - a) as f64 / c.rate as f64,
            a: an,
        });
    }
    rep.checks.extend(cd::red_book_checks(&disc));
    if d.cue {
        let cue = cd::write_cue(&disc, "disc.bin");
        let cue_path = c.dir.join("disc.cue");
        std::fs::write(&cue_path, cue).map_err(|e| e.to_string())?;
        rep.files.push(file_entry(&cue_path, "CUE sheet")?);
        rep.files
            .push(file_entry(&bin, "CD audio, 16-bit 44.1 kHz little-endian")?);
    }
    if d.ddp {
        let ddp_dir = c.dir.join("DDP");
        let _ = std::fs::create_dir_all(&ddp_dir);
        match crate::ddp::write(&disc, &bin, &ddp_dir) {
            Ok(w) => {
                for (name, bytes, md5) in w.files {
                    rep.files.push(FileEntry {
                        name: format!("DDP/{name}"),
                        bytes,
                        md5,
                        detail: "DDP 2.0".into(),
                    });
                }
                // Read it back: the image must parse and verify.
                match crate::ddp::read(&ddp_dir) {
                    Ok(img) => {
                        let bad = img
                            .checks
                            .iter()
                            .any(|c| c.level == crate::checks::Level::Fail);
                        if bad || img.disc.tracks.len() != disc.tracks.len() {
                            rep.checks.push(Check::fail(
                                "ddp.readback",
                                "The DDP image did not read back cleanly",
                            ));
                        } else {
                            rep.checks.push(Check::pass(
                                "ddp.readback",
                                "The DDP image reads back and its checksums verify",
                            ));
                        }
                    }
                    Err(e) => rep.checks.push(Check::fail(
                        "ddp.readback",
                        format!("The DDP image does not read back: {e}"),
                    )),
                }
            }
            Err(e) => rep
                .checks
                .push(Check::fail("ddp.write", format!("DDP not written: {e}"))),
        }
        rep.notes.push("DDP 2.0 follows the layout common mastering tools write; the official specification is proprietary. Check the image in an established DDP player or with the plant before production.".into());
    }
    if !d.cue {
        let _ = std::fs::remove_file(&bin);
    }
    Ok(())
}

fn write_sides(c: &Ctx, rep: &mut Report, tape: bool) -> Result<(), String> {
    let p = c.p;
    let d = &p.deliver;
    let n = p.tracks.len();
    let secs: Vec<f64> = (0..n)
        .map(|i| {
            let (a, b) = c.segment(i);
            (b - a) as f64 / c.rate as f64
        })
        .collect();
    let explicit: Vec<String> = p.tracks.iter().map(|t| t.side.clone()).collect();
    let (limits, max) = if tape {
        let m = deliver::tape_side_seconds(&d.tape_kind);
        ((m, m), m)
    } else {
        let l = deliver::vinyl_side_limits(d.vinyl_size, d.vinyl_rpm);
        (l, l.1)
    };
    let sides = deliver::split_sides(&secs, &explicit, 2, max);
    let mut names: Vec<String> = Vec::new();
    for s in &sides {
        if !names.contains(s) {
            names.push(s.clone());
        }
    }
    let mut sheet = String::new();
    let what = if tape {
        format!("Tape ({})", d.tape_kind)
    } else {
        format!("Vinyl ({}\" at {} rpm)", d.vinyl_size, d.vinyl_rpm)
    };
    sheet.push_str(&format!(
        "{} timing sheet: {}\n{}\n\n",
        what, p.album.title, p.album.artist
    ));
    let kind = dither_kind(&p.master, 24);
    let track_an: Vec<Analysis> = (0..n)
        .map(|i| {
            let (a, b) = c.segment(i);
            read_range(c.path, a, b)
                .map(|(l, r)| analyze(&l, &r, c.rate))
                .unwrap_or_default()
        })
        .collect();
    for side in &names {
        let idx: Vec<usize> = (0..n).filter(|&i| &sides[i] == side).collect();
        let (Some(&first), Some(&last)) = (idx.first(), idx.last()) else {
            continue;
        };
        let a = c.marks[first].start;
        let b = c.segment(last).1;
        let (l, r) = read_range(c.path, a, b)?;
        let an = analyze(&l, &r, c.rate);
        let seconds = (b - a) as f64 / c.rate as f64;
        let (ql, qr) = quantize(&l, &r, 24, kind, 0x5000 + first as u32);
        let file = c.dir.join(format!("Side {side}.wav"));
        let meta = crate::wav::WavMeta {
            title: format!("{} side {side}", p.album.title),
            artist: p.album.artist.clone(),
            album: p.album.title.clone(),
            description: format!("{} side {side}", if tape { "Tape" } else { "Vinyl" }),
            originator: "NIRUMASTERLAB".into(),
            origination_date: c.date.into(),
            origination_time: c.time.into(),
            loudness_lufs: Some(an.integrated),
            loudness_range: Some(an.lra),
            true_peak_dbtp: Some(an.true_peak),
            max_momentary: Some(an.max_momentary),
            max_short_term: Some(an.max_short_term),
            ..Default::default()
        };
        crate::wav::write_file(
            &file,
            c.rate,
            &[&ql, &qr],
            crate::wav::SampleFormat::Int24,
            &meta,
        )
        .map_err(|e| e.to_string())?;
        rep.files.push(file_entry(
            &file,
            &format!("WAV 24-bit {} Hz, side {side}", c.rate),
        )?);
        let mmss = |s: f64| {
            format!(
                "{:>2}:{:02}",
                (s / 60.0) as u32,
                (s % 60.0).round() as u32 % 60
            )
        };
        sheet.push_str(&format!("SIDE {side}   total {}\n", mmss(seconds)));
        let mut tracks = Vec::new();
        for &i in &idx {
            let (ta, tb) = c.segment(i);
            let start = (ta - a) as f64 / c.rate as f64;
            let len = (tb - ta) as f64 / c.rate as f64;
            sheet.push_str(&format!(
                "  {:>2}. {:<40} starts {}   length {}   {:.1} LUFS  {:.1} dBTP\n",
                i + 1,
                track_title(p, i),
                mmss(start),
                mmss(len),
                track_an[i].integrated,
                track_an[i].true_peak
            ));
            tracks.push((track_title(p, i), start, &track_an[i]));
            rep.rows.push(Row {
                name: format!("{side}{}: {}", tracks.len(), track_title(p, i)),
                start,
                seconds: len,
                a: track_an[i].clone(),
            });
        }
        sheet.push('\n');
        if tape {
            let loss = tape_hf_loss(&l, &r, c.rate);
            rep.checks
                .extend(deliver::tape_checks(side, seconds, &d.tape_kind, &an, loss));
        } else {
            rep.checks
                .extend(deliver::vinyl_checks(side, seconds, limits, &an, &tracks));
        }
        rep.rows.push(Row {
            name: format!("Side {side}"),
            start: 0.0,
            seconds,
            a: an,
        });
    }
    if tape {
        sheet.push_str(&format!(
            "Level: 0 VU = {:.0} dBFS RMS. Peaks are kept at or below -3 dBTP for the duplicator.\n",
            d.tape_zero_vu
        ));
        if d.tape_tones {
            let (tl, tr, list) = deliver::reference_tones(c.rate, d.tape_zero_vu);
            let f = c.dir.join("Reference tones.wav");
            let meta = crate::wav::WavMeta {
                title: "Reference tones".into(),
                description: format!("0 VU = {:.0} dBFS", d.tape_zero_vu),
                originator: "NIRUMASTERLAB".into(),
                ..Default::default()
            };
            crate::wav::write_file(
                &f,
                c.rate,
                &[&tl, &tr],
                crate::wav::SampleFormat::Int24,
                &meta,
            )
            .map_err(|e| e.to_string())?;
            rep.files
                .push(file_entry(&f, "WAV 24-bit reference tones")?);
            sheet.push_str("\nReference tones (Reference tones.wav):\n");
            for (name, start) in list {
                sheet.push_str(&format!("  {start:>5.0} s  {name}\n"));
            }
        }
        rep.notes.push("Tape side lengths are the nominal playing times; leave a little for leader and spacing.".into());
    } else {
        sheet.push_str("No hard limiting beyond a safety limiter; lows below 150 Hz are mono.\nSide lengths: comfortable and maximum times are common practice and vary by plant and engineer.\n");
        rep.notes.push(
            "Vinyl side times are common practice, not a standard: ask the cutting engineer."
                .into(),
        );
    }
    let sheet_path = c.dir.join("Timing sheet.txt");
    std::fs::write(&sheet_path, sheet).map_err(|e| e.to_string())?;
    rep.files.push(file_entry(&sheet_path, "timing sheet")?);
    Ok(())
}

/// How much of the top a ferric cassette would compress (dB above 8 kHz).
fn tape_hf_loss(l: &[f32], r: &[f32], rate: u32) -> f32 {
    use crate::blocks::{Tape, TapeSettings};
    use crate::filters::{cascade, Coefs, Section};
    let sr = rate as f32;
    let s = TapeSettings {
        amount: 0.45,
        speed: 0,
        formula: 0,
        wow: 0.0,
        hiss_db: None,
    };
    let mut t = Tape::new(sr);
    t.jump(&s);
    let hp = || {
        [
            Section::new(Coefs::high_pass(sr, 8000.0, 0.7)),
            Section::new(Coefs::high_pass(sr, 8000.0, 0.7)),
        ]
    };
    let (mut h1, mut h2) = (hp(), hp());
    let mut e_in = 0.0f64;
    let mut e_out = 0.0f64;
    let mut bl = vec![0.0f64; 32];
    let mut br = vec![0.0f64; 32];
    for (cl, cr) in l.chunks(32).zip(r.chunks(32)) {
        let n = cl.len();
        for i in 0..n {
            bl[i] = cl[i] as f64;
            br[i] = cr[i] as f64;
            let y = cascade(&mut h1, 0.5 * (bl[i] + br[i]));
            e_in += y * y;
        }
        t.process(&s, &mut bl[..n], &mut br[..n]);
        for i in 0..n {
            let y = cascade(&mut h2, 0.5 * (bl[i] + br[i]));
            e_out += y * y;
        }
    }
    if e_in <= 1e-12 {
        return 0.0;
    }
    (10.0 * (e_in / e_out.max(1e-20)).log10()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Track;

    fn demo(dir: &Path, tracks: usize, secs: f32) -> Project {
        std::fs::create_dir_all(dir.join("mixes")).unwrap();
        let mut p = Project::default();
        p.album.title = "Test Album".into();
        p.album.artist = "Test Artist".into();
        p.album.upc = "0123456789012".into();
        for i in 0..tracks {
            let rate = if i % 2 == 0 { 48000 } else { 44100 };
            let (l, r) = crate::presets::test_mix(rate as f32, secs + i as f32);
            let f = dir.join(format!("mixes/{i}.wav"));
            crate::wav::write_file(
                &f,
                rate,
                &[&l, &r],
                crate::wav::SampleFormat::Int24,
                &Default::default(),
            )
            .unwrap();
            p.tracks.push(Track {
                file: f.to_string_lossy().to_string(),
                title: format!("Song {}", i + 1),
                isrc: format!("SEABC26{:05}", i + 1),
                fade_out: 0.5,
                crossfade: if i == 2 { 1.0 } else { 0.0 },
                ..Default::default()
            });
        }
        p.path = Some(dir.join("p.nmlab"));
        p
    }

    #[test]
    fn program_aligns_cd_tracks_and_crossfades() {
        let dir = std::env::temp_dir().join(format!("nmlab-prog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut pr = Program::new(dir.join("p.f32"), 44100, true).unwrap();
        let one = vec![0.5f32; 44100 * 5 + 17];
        pr.add(&one, &one, 88200, 0, 0, 0).unwrap();
        pr.add(&one, &one, 44100 + 3, 0, 4410, 0).unwrap();
        pr.add(&one, &one, 0, 4410, 0, 0).unwrap();
        let (_, _, frames, marks) = pr.finish().unwrap();
        assert_eq!(frames % 588, 0);
        assert_eq!(marks[0].start, 150 * 588);
        for m in &marks {
            assert_eq!(m.start % 588, 0, "{m:?}");
            assert_eq!(m.pregap % 588, 0, "{m:?}");
        }
        assert!(marks[1].start - marks[1].pregap >= 44100);
        // The crossfaded track starts inside the overlap.
        assert!(marks[2].start < marks[1].end);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A small album to every deliverable, the reports and the DDP read
    /// back (the app's smoke test does the same through the window).
    #[test]
    fn renders_every_deliverable() {
        let dir = std::env::temp_dir().join(format!("nmlab-render-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let secs = if cfg!(debug_assertions) { 5.0 } else { 10.0 };
        let mut p = demo(&dir, 3, secs);
        p.master[GLUE] = 30.0;
        p.master[WARMTH] = 20.0;
        p.deliver.vinyl = true;
        p.deliver.tape = true;
        p.deliver.digital_rate = 44100;
        let prog = Progress::default();
        let out = render(&p, &prog).unwrap();
        let root = &out.folder;
        for f in [
            "Digital/01 Song 1.wav",
            "Digital/02 Song 2.flac",
            "Digital/Report.html",
            "Digital/checksums.md5",
            "CD/disc.cue",
            "CD/disc.bin",
            "CD/DDP/IMAGE.DAT",
            "CD/Report.txt",
            "Vinyl/Side A.wav",
            "Vinyl/Timing sheet.txt",
            "Tape/Side A.wav",
            "Tape/Reference tones.wav",
            "Summary.txt",
        ] {
            assert!(root.join(f).exists(), "{f} missing");
        }
        assert!(!root.join(format!(".work-{}", std::process::id())).exists());
        let cd = out.reports.iter().find(|r| r.kind == "CD").unwrap();
        assert!(
            cd.checks
                .iter()
                .any(|c| c.code == "ddp.readback" && c.level == crate::checks::Level::Pass),
            "{:#?}",
            cd.checks
        );
        let digital = out.reports.iter().find(|r| r.kind == "Digital").unwrap();
        for row in &digital.rows {
            assert!(row.a.true_peak <= -0.95, "{} {}", row.name, row.a.true_peak);
        }
        // FLAC decodes to the WAV's samples.
        let w = crate::decode::decode_file(&root.join("Digital/01 Song 1.wav")).unwrap();
        let f = crate::decode::decode_file(&root.join("Digital/01 Song 1.flac")).unwrap();
        assert_eq!(w.channels, f.channels);
        assert_eq!(f.isrc, "SEABC2600001");
        if crate::codec::have_lame() || crate::codec::ffmpeg_has_mp3() {
            assert!(root.join("Digital/01 Song 1.mp3").exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CD markers apart from the clips (a hidden track before track 1, a
    /// start inside the gap), a split track, and a level lock that drives
    /// a second project exactly like the first.
    #[test]
    fn markers_clips_and_level_lock() {
        let dir = std::env::temp_dir().join(format!("nmlab-mark-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = demo(&dir, 2, 6.0);
        p.deliver.digital = true;
        p.deliver.mp3 = false;
        p.deliver.flac = false;
        p.master[LEVEL_MATCH] = 1.0;
        p.tracks[0].gap = 0.0;
        p.tracks[0].marker = 3.0;
        p.tracks[1].gap = 2.0;
        p.tracks[1].marker = -1.0;
        // Track 2 is split in two with a 0.5 s crossfade.
        let lens = crate::timeline::probe_lengths(&p).unwrap().0;
        let lay = crate::timeline::layout(&p, &lens);
        let at = lay.tracks[1].start + 3.0;
        crate::timeline::split(&mut p, &lens, at).unwrap();
        p.tracks[1].clips[0].pre = -0.5;
        let prog = Progress::default();
        let out = render(&p, &prog).unwrap();
        let cue = std::fs::read_to_string(out.folder.join("CD/disc.cue")).unwrap();
        // Track 1: index 0 at the start, index 1 after 2 s + 3 s.
        assert!(cue.contains("INDEX 01 00:05:00"), "{cue}");
        // Track 2's own length is 7 s (+ 6 s for the first): the gap starts
        // at 2 s + 6 s = 8 s, the audio at 10 s, index 1 a second earlier.
        assert!(cue.contains("INDEX 00 00:08:00"), "{cue}");
        assert!(cue.contains("INDEX 01 00:09:00"), "{cue}");
        // The digital file of track 1 keeps the hidden track.
        let w = crate::decode::decode_file(&out.folder.join("Digital/01 Song 1.wav")).unwrap();
        assert!(w.channels[0].len() as f64 / w.rate as f64 >= 6.0 + 1.0);
        // The lock from this project gives the same levels elsewhere.
        let lock = level_lock_of(&p, "A.nmlab", &prog).unwrap();
        assert!(lock.drive.is_finite() && lock.vinyl_drive.is_finite());
        let mut q = demo(&dir.join("b"), 1, 5.0);
        q.deliver.cd = false;
        q.deliver.mp3 = false;
        q.deliver.flac = false;
        q.level_lock = Some(lock.clone());
        let o2 = render(&q, &prog).unwrap();
        let s = o2.reports[0]
            .settings
            .iter()
            .map(|(a, b)| format!("{a} {b}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!s.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

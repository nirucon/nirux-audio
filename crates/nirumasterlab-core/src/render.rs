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

/// A name for a file or folder of this project: [`file_name`], in plain
/// ASCII when the project asks for safe names (0.60, the default:
/// "The Hill of Čachtice" is written "The Hill of Cachtice").
pub fn safe_name(p: &Project, s: &str) -> String {
    if p.deliver.ascii_names {
        fold_name(&file_name(s))
    } else {
        file_name(s)
    }
}

/// A file name in plain ASCII (spaces left by characters with no plain
/// form are joined; "Untitled" when nothing is left).
fn fold_name(s: &str) -> String {
    let t = crate::wav::ascii_only(s);
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.trim_matches('.').trim().to_string();
    if t.is_empty() {
        "Untitled".into()
    } else {
        t
    }
}

/// The album's folder name (the title, else "Master").
fn album_folder(p: &Project) -> String {
    safe_name(
        p,
        if p.album.title.trim().is_empty() {
            "Master"
        } else {
            &p.album.title
        },
    )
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
    let (l, r, rate) = crate::timeline::compose_track(p, i)?;
    // The album's plugin inserts before the NIRUMASTERLAB chain.
    let pre: Vec<&crate::project::Insert> = p.inserts.iter().filter(|x| !x.post).collect();
    let (l, r) = crate::inserts::process(p, &pre, l, r, rate)?;
    Ok((l, r, rate))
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
) -> Result<(TrackOut, Vec<crate::spots::Spot>), String> {
    let (l, r, rate) = load_track(p, i)?;
    let t = &p.tracks[i];
    // 0.60: the mix's problem spots (after its spot fixes) for the reports.
    let spots = crate::spots::find(&l, &r, rate);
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
        let res = offline::render_jobs(&jobs, &p.tone_of(i), &il, &ir, orate);
        let post: Vec<&crate::project::Insert> = p.inserts.iter().filter(|x| x.post).collect();
        for (k, (a, b, info)) in ks.into_iter().zip(res) {
            // The album's plugin inserts after the chain, before the fades.
            let (mut a, mut b) = crate::inserts::process(p, &post, a, b, orate)?;
            crate::timeline::outer_fades(&mut a, &mut b, orate, t);
            out.push((k, a, b, info));
        }
    }
    out.sort_by_key(|o| o.0);
    Ok((out, spots))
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
        let (_, _, info) = offline::render_track(
            &values_for(p, *ceiling),
            *profile,
            &p.tone_of(loudest.0),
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
pub fn level_lock_of(
    p: &Project,
    from: &str,
    prog: &Progress,
) -> Result<crate::project::LevelLock, String> {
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

// ---------------------------------------------------------------- names

/// The values a file name template can use (see [`name_from_template`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NameFields {
    /// The track number in the album (1 based).
    pub number: u32,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub isrc: String,
    pub year: String,
    /// The vinyl or tape side set on the track ("A"), else empty.
    pub side: String,
    pub catalog: String,
}

impl NameFields {
    /// Track `i` of a project (the track's artist, else the album's; the
    /// release year, else the year).
    pub fn for_track(p: &Project, i: usize) -> NameFields {
        let tags = crate::export::Tags::for_track(p, i);
        NameFields {
            number: i as u32 + 1,
            year: tags.year(),
            title: tags.title,
            artist: tags.artist,
            album: tags.album,
            isrc: tags.isrc,
            side: p.tracks[i].side.trim().to_string(),
            catalog: p.album.catalog.trim().to_string(),
        }
    }
}

/// A piece of a name with the characters a file name cannot hold
/// replaced (as [`file_name`] does), nothing else changed.
fn name_part(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

/// A file name (without extension) from a template: `{n}` the track
/// number with two digits ("01"; "100" past 99), `{nn}` the number as it
/// is ("1"), `{title}`, `{artist}`, `{album}`, `{isrc}`, `{year}`,
/// `{side}`, `{catalog}`. Anything else in braces stays as written.
/// The result follows the [`file_name`] rules (no slashes or control
/// characters, single spaces, no dots at the ends, "Untitled" when
/// empty) and is at most 200 bytes. An empty template is the default,
/// which gives exactly the names 0.12 wrote ("01 Title").
pub fn name_from_template(template: &str, f: &NameFields) -> String {
    let template = if template.trim().is_empty() {
        crate::project::DEFAULT_NAME_TEMPLATE
    } else {
        template
    };
    if template == crate::project::DEFAULT_NAME_TEMPLATE {
        // 0.12's names, character for character.
        return format!("{:02} {}", f.number, file_name(&f.title));
    }
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&name_part(&rest[..open]));
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&name_part(&rest[open..]));
            rest = "";
            break;
        };
        let key = &after[..close];
        let v = match key {
            "n" => Some(format!("{:02}", f.number)),
            "nn" => Some(f.number.to_string()),
            "title" => Some(f.title.clone()),
            "artist" => Some(f.artist.clone()),
            "album" => Some(f.album.clone()),
            "isrc" => Some(f.isrc.clone()),
            "year" => Some(f.year.clone()),
            "side" => Some(f.side.clone()),
            "catalog" => Some(f.catalog.clone()),
            _ => None,
        };
        match v {
            Some(v) => out.push_str(&name_part(&v)),
            None => out.push_str(&name_part(&rest[open..open + close + 2])),
        }
        rest = &after[close + 1..];
    }
    out.push_str(&name_part(rest));
    let t = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.trim_matches('.').trim().to_string();
    if t.is_empty() {
        return "Untitled".into();
    }
    let mut cut = t.len().min(200);
    while !t.is_char_boundary(cut) {
        cut -= 1;
    }
    t[..cut].trim_end().to_string()
}

/// The file names of tracks `tracks` (album indices) from the project's
/// template; a name that repeats gets " (2)", " (3)", ...
fn track_names(p: &Project, tracks: &[usize]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(tracks.len());
    for &i in tracks {
        let mut base = name_from_template(&p.deliver.name_template, &NameFields::for_track(p, i));
        if p.deliver.ascii_names {
            base = fold_name(&base);
        }
        let mut name = base.clone();
        let mut k = 2;
        while out.iter().any(|o| o.to_lowercase() == name.to_lowercase()) {
            name = format!("{base} ({k})");
            k += 1;
        }
        out.push(name);
    }
    out
}

// ---------------------------------------------------------------- selections

/// What [`render_selection`] renders.
#[derive(Clone, Debug, PartialEq)]
pub enum Selection {
    /// These tracks (album indices from 0): the Digital deliverable's
    /// files of each, mastered, numbered and named exactly as in the
    /// album render (album level, crossfades with neighbours included).
    Tracks(Vec<usize>),
    /// A range of the timeline (seconds, as `timeline::layout` places
    /// the album): the program of every selected deliverable cut to it,
    /// one WAV each (a bounce of the range with the album's mastering).
    Range { start: f64, end: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Full,
    Tracks,
    Range(f64, f64),
}

/// Which tracks a render masters and writes.
struct Scope {
    /// The program's entries in order: (album index, phantom). A phantom
    /// is the gap (and CD marker) of a track that is not rendered, so the
    /// file before it ends where it ends in the album.
    order: Vec<(usize, bool)>,
    /// Per album track: its files are written.
    write: Vec<bool>,
    mode: Mode,
    /// The album's layout (for ranges).
    spans: Vec<crate::timeline::Span>,
}

impl Scope {
    fn full(n: usize) -> Scope {
        Scope {
            order: (0..n).map(|i| (i, false)).collect(),
            write: vec![true; n],
            mode: Mode::Full,
            spans: Vec::new(),
        }
    }

    /// The wanted tracks, the neighbours their files share audio with (a
    /// crossfade, or a CD marker that moves the next start into its
    /// audio), everything in between for a range, and a phantom after
    /// each run.
    fn select(
        p: &Project,
        wanted: &[bool],
        mode: Mode,
        spans: Vec<crate::timeline::Span>,
    ) -> Scope {
        let n = p.tracks.len();
        let mut need = wanted.to_vec();
        for i in 0..n {
            if !wanted[i] {
                continue;
            }
            if i > 0 && p.tracks[i].crossfade > 0.0 {
                need[i - 1] = true;
            }
            if let Some(t) = p.tracks.get(i + 1) {
                if t.crossfade > 0.0 || t.marker > 0.0 {
                    need[i + 1] = true;
                }
            }
        }
        if let Mode::Range(..) = mode {
            if let (Some(a), Some(b)) =
                (need.iter().position(|&x| x), need.iter().rposition(|&x| x))
            {
                for x in &mut need[a..=b] {
                    *x = true;
                }
            }
        }
        let mut order = Vec::new();
        for i in 0..n {
            if need[i] {
                order.push((i, false));
            } else if i > 0 && need[i - 1] {
                order.push((i, true));
            }
        }
        Scope {
            order,
            write: wanted.to_vec(),
            mode,
            spans,
        }
    }
}

/// The album tracks (songs) of a render (0.60): the program's entries
/// split at the tracks' markers, so the files, CD tracks and timing
/// sheets follow the songs while every track was mastered whole.
struct Songs {
    /// The project by song (`Project::by_song`).
    q: Project,
    /// As `Scope::order` and `Scope::write`, by song.
    order: Vec<(usize, bool)>,
    write: Vec<bool>,
    /// Per song: the project's track it is in.
    source: Vec<usize>,
    /// Per song: its track holds more than one song.
    shared: Vec<bool>,
    /// The program is split (not for a range bounce).
    split: bool,
}

impl Songs {
    fn new(p: &Project, scope: &Scope) -> Songs {
        let split = !matches!(scope.mode, Mode::Range(..))
            && p.tracks.iter().any(|t| !t.markers.is_empty());
        if !split {
            let n = p.tracks.len();
            return Songs {
                q: p.clone(),
                order: scope.order.clone(),
                write: scope.write.clone(),
                source: (0..n).collect(),
                shared: vec![false; n],
                split,
            };
        }
        let q = p.by_song();
        let mut first = Vec::with_capacity(p.tracks.len());
        let mut source = Vec::new();
        let mut shared = Vec::new();
        for (i, t) in p.tracks.iter().enumerate() {
            first.push(source.len());
            for _ in 0..t.songs() {
                source.push(i);
                shared.push(t.songs() > 1);
            }
        }
        let mut order = Vec::new();
        for &(i, phantom) in &scope.order {
            if phantom {
                order.push((first[i], true));
            } else {
                for k in 0..p.tracks[i].songs() {
                    order.push((first[i] + k, false));
                }
            }
        }
        let write = source.iter().map(|&i| scope.write[i]).collect();
        Songs {
            q,
            order,
            write,
            source,
            shared,
            split,
        }
    }

    /// The program's marks (per entry of `scope.order`) split at the
    /// markers: per entry of `self.order`. A cut is sample exact on the
    /// marker (the files join gaplessly in order), on a CD the nearest
    /// sector (CD frame).
    fn marks(&self, p: &Project, scope: &Scope, marks: &[Mark], rate: u32, cd: bool) -> Vec<Mark> {
        if !self.split {
            return marks.to_vec();
        }
        let step = if cd { SAMPLES_PER_SECTOR as u64 } else { 1 };
        let mut out = Vec::with_capacity(self.order.len());
        for (k, &(i, phantom)) in scope.order.iter().enumerate() {
            let m = marks[k];
            let t = &p.tracks[i];
            if phantom || t.markers.is_empty() {
                out.push(m);
                continue;
            }
            let mut cur = m;
            let mut prev = m.start.max(m.audio);
            for mk in &t.markers {
                let mut x = m.audio + (mk.at.max(0.0) * rate as f64).round() as u64;
                if cd {
                    x = (x + step / 2) / step * step;
                }
                // Each song at least a frame (a sector) long, inside the track.
                let x = x.max(prev + step).min(m.end.max(prev));
                out.push(Mark { end: x, ..cur });
                cur = Mark {
                    pregap: x,
                    start: x,
                    audio: x,
                    end: m.end,
                };
                prev = x;
            }
            out.push(cur);
        }
        out
    }
}

/// Render a selection (see [`Selection`]) into `<album>/Selection <date>
/// <time>` in the deliverables folder: the same pipeline, levels and
/// files as [`render`], for part of the album.
pub fn render_selection(p: &Project, sel: &Selection, prog: &Progress) -> Result<Outcome, String> {
    let started = std::time::Instant::now();
    let n = p.tracks.len();
    if n == 0 {
        return Err("no tracks to render".into());
    }
    prog.set(0.0, "Reading the mixes");
    let (lens, _) = crate::timeline::probe_lengths(p)?;
    let lay = crate::timeline::layout(p, &lens);
    let mut q = p.clone();
    let (wanted, mode, seconds) = match sel {
        Selection::Tracks(v) => {
            if v.is_empty() {
                return Err("no tracks are selected".into());
            }
            let mut w = vec![false; n];
            for &i in v {
                *w.get_mut(i).ok_or("a selected track is not in the album")? = true;
            }
            // The per-track files are the Digital deliverable's.
            q.deliver.digital = true;
            q.deliver.cd = false;
            q.deliver.vinyl = false;
            q.deliver.tape = false;
            let s = (0..n)
                .filter(|&i| w[i])
                .map(|i| lay.tracks[i].end - lay.tracks[i].start)
                .sum();
            (w, Mode::Tracks, s)
        }
        Selection::Range { start, end } => {
            let a = start.max(0.0);
            let b = end.min(lay.total);
            if b <= a + 0.001 {
                return Err("the range is empty".into());
            }
            let w: Vec<bool> = lay
                .tracks
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let from = if i == 0 { 0.0 } else { s.pregap };
                    from < b && s.end > a
                })
                .collect();
            if !w.iter().any(|&x| x) {
                return Err("the range holds no track".into());
            }
            (w, Mode::Range(a, b), b - a)
        }
    };
    let (plan, lengths) = make_plan(&q, false)?;
    let album = album_folder(p);
    let (_, date, time) = now_local();
    let base = p
        .out_dir()
        .join(&album)
        .join(format!("Selection {date} {}", time.replace(':', ".")));
    // Two selections in the same second get their own folders.
    let mut root = base.clone();
    let mut k = 2;
    while root.exists() {
        root = PathBuf::from(format!("{} ({k})", base.display()));
        k += 1;
    }
    let scope = Scope::select(p, &wanted, mode, lay.tracks.clone());
    let mut out = run(&q, prog, &plan, &lengths, &root, &scope)?;
    out.audio_seconds = seconds;
    out.wall_seconds = started.elapsed().as_secs_f64();
    Ok(out)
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
    let album = album_folder(p);
    let root = p.out_dir().join(&album);
    let mut outcome = run(
        p,
        prog,
        &plan,
        &lengths,
        &root,
        &Scope::full(p.tracks.len()),
    )?;
    outcome.audio_seconds = lengths.iter().sum();
    outcome.wall_seconds = started.elapsed().as_secs_f64();
    Ok(outcome)
}

/// The render into `root` with a work folder that is removed again.
fn run(
    p: &Project,
    prog: &Progress,
    plan: &Plan,
    lengths: &[f64],
    root: &Path,
    scope: &Scope,
) -> Result<Outcome, String> {
    std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let work = root.join(format!(".work-{}", std::process::id()));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = render_inner(p, prog, plan, lengths, root, &work, scope);
    let _ = std::fs::remove_dir_all(&work);
    let mut outcome = result?;
    outcome.folder = root.to_path_buf();
    Ok(outcome)
}

fn render_inner(
    p: &Project,
    prog: &Progress,
    plan: &Plan,
    lengths: &[f64],
    root: &Path,
    work: &Path,
    scope: &Scope,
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
    let mut rendered = vec![false; n];
    let mut spots: Vec<Option<Vec<crate::spots::Spot>>> = vec![None; n];
    let workers = std::thread::available_parallelism()
        .map(|v| v.get())
        .unwrap_or(2)
        .clamp(1, 8)
        / 2;
    let workers = workers.max(1);
    let entries = &scope.order;
    let real_total = entries.iter().filter(|e| !e.1).count().max(1);
    let mut real_done = 0;
    let mut e0 = 0;
    while e0 < entries.len() {
        prog.cancelled()?;
        // The next `workers` tracks to master (and the phantoms between).
        let mut e1 = e0;
        let mut count = 0;
        while e1 < entries.len() && (count < workers || entries[e1].1) {
            if !entries[e1].1 {
                count += 1;
            }
            e1 += 1;
        }
        let first = entries[e0..e1]
            .iter()
            .find(|e| !e.1)
            .map(|e| e.0)
            .unwrap_or(entries[e0].0);
        prog.set(
            0.05 + 0.6 * real_done as f32 / real_total as f32,
            &format!("Mastering track {} of {n}", first + 1),
        );
        let reals: Vec<usize> = entries[e0..e1]
            .iter()
            .filter(|e| !e.1)
            .map(|e| e.0)
            .collect();
        let results: Vec<Result<(TrackOut, Vec<crate::spots::Spot>), String>> =
            std::thread::scope(|s| {
                let hs: Vec<_> = reals
                    .iter()
                    .map(|&i| {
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
        let mut results = results.into_iter();
        for &(i, phantom) in &entries[e0..e1] {
            let t = &p.tracks[i];
            if phantom {
                for pr in programs.iter_mut() {
                    let rate = pr.rate as f64;
                    pr.add(
                        &[],
                        &[],
                        (t.gap * rate) as u64,
                        0,
                        0,
                        (t.marker * rate).round() as i64,
                    )?;
                }
                continue;
            }
            let (outs, found) = results
                .next()
                .unwrap_or_else(|| Err("a render thread failed".into()))?;
            spots[i] = Some(found);
            let next_x = p.tracks.get(i + 1).map(|t| t.crossfade).unwrap_or(0.0);
            for (k, a, b, info) in outs {
                let rate = programs[k].rate as f64;
                if k == 0 {
                    infos[i] = info;
                    rendered[i] = true;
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
        real_done += reals.len();
        e0 = e1;
    }
    let (created, date, time) = now_local();
    let mut outcome = Outcome::default();
    let total = plan.outs.len() as f32;
    let songs = Songs::new(p, scope);
    let mut range_rep = Report {
        kind: "Selection".into(),
        album: p.album.title.clone(),
        artist: p.album.artist.clone(),
        created: created.clone(),
        preset: p.preset.clone(),
        ..Default::default()
    };
    for (k, prog_k) in programs.into_iter().enumerate() {
        prog.cancelled()?;
        let (o, _, _, ceiling) = plan.outs[k];
        prog.set(
            0.65 + 0.35 * k as f32 / total,
            &format!("Writing {}", o.name()),
        );
        let (path, rate, frames, marks) = prog_k.finish()?;
        let range = match scope.mode {
            Mode::Range(a, b) => Some((a, b)),
            _ => None,
        };
        let marks = songs.marks(p, scope, &marks, rate, o == Out::Cd);
        let dir = if range.is_some() {
            root.to_path_buf()
        } else {
            root.join(o.name())
        };
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let ctx = Ctx {
            p: &songs.q,
            path: &path,
            rate,
            frames,
            marks: &marks,
            dir: &dir,
            ceiling,
            date: &date,
            time: &time,
            created: &created,
            lengths,
            cd: o == Out::Cd,
            order: &songs.order,
            write: &songs.write,
            source: &songs.source,
            shared: &songs.shared,
            full: scope.mode == Mode::Full,
        };
        if let Some((a, b)) = range {
            write_range(&ctx, o, k, a, b, &scope.spans, &mut range_rep)?;
            continue;
        }
        let mut rep = Report {
            kind: o.name().into(),
            album: p.album.title.clone(),
            artist: p.album.artist.clone(),
            created: created.clone(),
            preset: p.preset.clone(),
            ..Default::default()
        };
        settings_lines(p, &mut rep, rate, ceiling, &infos, &rendered);
        match o {
            Out::Digital => write_digital(&ctx, &mut rep, prog)?,
            Out::Cd => write_cd(&ctx, &mut rep)?,
            Out::Vinyl => write_sides(&ctx, &mut rep, false)?,
            Out::Tape => write_sides(&ctx, &mut rep, true)?,
        }
        // 0.60: the mixes' problem spots and the fixes made for them.
        for (i, found) in spots.iter().enumerate() {
            if let Some(found) = found {
                let t = &p.tracks[i];
                if !found.is_empty() || !t.spot_fixes.is_empty() {
                    rep.spots.push(crate::report::SpotRow {
                        track: track_title(p, i),
                        spots: found.clone(),
                        fixed: t.spot_fixes.clone(),
                    });
                }
            }
        }
        rep.write(&dir).map_err(|e| e.to_string())?;
        outcome.reports.push(rep);
    }
    if let Mode::Range(a, b) = scope.mode {
        range_rep
            .settings
            .insert(0, ("Range".into(), format!("{} to {}", clock(a), clock(b))));
        for (i, info) in infos.iter().enumerate() {
            if rendered[i] {
                range_rep.settings.push((
                    format!("Track {} level", i + 1),
                    format!(
                        "{}: input {:+.1} dB, drive {:+.1} dB",
                        p.tracks[i].name(),
                        info.auto_in,
                        info.drive
                    ),
                ));
            }
        }
        range_rep.write(root).map_err(|e| e.to_string())?;
        outcome.reports.push(range_rep);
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

/// Checks on one track's own audio: their places lie in track `i`.
fn on_track(mut checks: Vec<Check>, i: usize) -> Vec<Check> {
    for c in checks.iter_mut() {
        for s in c.at.iter_mut() {
            s.track = Some((i, 0.0));
        }
    }
    checks
}

/// A codec check with where the decoded audio goes over 0 dBTP.
fn codec_at(c: Check, (l, r, rate): (&[f32], &[f32], u32), i: usize) -> Check {
    if c.level < crate::checks::Level::Warn {
        return c;
    }
    let mut at = crate::analysis::overs(l, r, rate, 0.0);
    if at.is_empty() {
        // Close to clipping: the highest places.
        let a = crate::analysis::overs(l, r, rate, -0.3);
        at = a;
    }
    on_track(vec![c.at(at)], i).remove(0)
}

/// "1:05.250" for a time in seconds.
fn clock(s: f64) -> String {
    let ms = (s.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

fn settings_lines(
    p: &Project,
    rep: &mut Report,
    rate: u32,
    ceiling: f32,
    infos: &[offline::Rendered],
    rendered: &[bool],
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
        if !rendered[i] {
            continue;
        }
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
    /// Per program entry (see `Scope::order`).
    marks: &'a [Mark],
    dir: &'a Path,
    ceiling: f32,
    date: &'a str,
    time: &'a str,
    created: &'a str,
    lengths: &'a [f64],
    cd: bool,
    order: &'a [(usize, bool)],
    write: &'a [bool],
    /// Per album track (song, 0.60): the project's track it is in, and
    /// whether that track holds more than one song.
    source: &'a [usize],
    shared: &'a [bool],
    /// The whole album (not a selection).
    full: bool,
}

impl Ctx<'_> {
    /// Program entry k's segment: from its start to the next start.
    fn segment(&self, k: usize) -> (u64, u64) {
        let m = &self.marks[k];
        // A file starts at index 1, but the first one keeps a hidden track
        // that sits before it (only a CD has a pregap to hide it in).
        let a = if self.order[k].0 == 0 && !self.cd {
            m.start.min(m.audio)
        } else {
            m.start
        };
        let b = self
            .marks
            .get(k + 1)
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

pub fn dither_kind(values: &[f32], bits: u32) -> DitherKind {
    // The noise shaping curve (0.15; older projects: F-weighted).
    let curve = values
        .get(DITHER_SHAPE)
        .map(|v| v.round() as usize)
        .unwrap_or(0);
    match values[DITHER].round() as usize {
        1 => DitherKind::Off,
        2 => DitherKind::Tpdf,
        3 => DitherKind::shaped(curve),
        _ if bits <= 16 => DitherKind::shaped(curve),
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

/// A cover file the tag writers take: readable, JPEG or PNG.
fn cover_usable(path: &Path) -> Result<(), String> {
    let mut head = [0u8; 8];
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.read_exact(&mut head)
        .map_err(|_| format!("{}: not a picture", path.display()))?;
    if head.starts_with(&[0xff, 0xd8, 0xff]) || &head == b"\x89PNG\r\n\x1a\n" {
        Ok(())
    } else {
        Err(format!("{}: not a JPEG or PNG picture", path.display()))
    }
}

/// What one track's writer gives back.
#[derive(Default)]
struct Part {
    rep: Report,
    adm: Vec<Check>,
}

fn write_digital(c: &Ctx, rep: &mut Report, prog: &Progress) -> Result<(), String> {
    use crate::export::Tags;
    let p = c.p;
    let d = &p.deliver;
    let n = p.tracks.len();
    // 16 or 24-bit integer, or 32-bit float (the master as it is: no
    // dither; FLAC, which has no float, is then 24-bit).
    let bits = match d.digital_bits {
        0..=16 => 16,
        32 => 32,
        _ => 24,
    };
    let int_bits = bits.min(24);
    let kind = dither_kind(&p.master, int_bits);
    let album_picture = if p.album.cover.is_empty() {
        None
    } else {
        crate::flac::Picture::from_file(&p.resolve(&p.album.cover)).ok()
    };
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
    let can_aac = crate::codec::ffmpeg_has_aac();
    if d.aac && !can_aac {
        rep.checks.push(Check::warn(
            "aac.encoder",
            "No AAC encoder: install ffmpeg for the M4A files",
        ));
    }
    let can_opus = crate::codec::ffmpeg_has_opus();
    if d.opus && !can_opus {
        rep.checks.push(Check::warn(
            "opus.encoder",
            "No Opus encoder: install ffmpeg (with libopus) for the Opus files",
        ));
    }
    let encoder = format!("NIRUMASTERLAB {}", env!("CARGO_PKG_VERSION"));
    let rate_k = format!("{:.1} kHz", c.rate as f32 / 1000.0).replace(".0 ", " ");
    // The tracks to write: (program entry, album index) and their names.
    let todo: Vec<(usize, usize)> = (0..c.marks.len())
        .filter_map(|k| {
            let (i, phantom) = c.order[k];
            (!phantom && c.write[i]).then_some((k, i))
        })
        .collect();
    let names = track_names(p, &todo.iter().map(|x| x.1).collect::<Vec<_>>());
    let mut adm_checks: Vec<Check> = Vec::new();
    // Tracks are written in parallel (encoders and codec checks run as
    // separate processes), a few at a time, and reported in order.
    let par = std::thread::available_parallelism()
        .map(|v| v.get())
        .unwrap_or(2)
        .clamp(1, 4);
    let mut j0 = 0;
    while j0 < todo.len() {
        prog.cancelled()?;
        let j1 = (j0 + par).min(todo.len());
        let parts: Vec<Result<Part, String>> = std::thread::scope(|sc| {
            let hs: Vec<_> = (j0..j1)
                .map(|j| {
                    let (album_picture, rate_k, encoder) = (&album_picture, &rate_k, &encoder);
                    let (k, i) = todo[j];
                    let name = names[j].clone();
                    sc.spawn(move || -> Result<Part, String> {
                        let mut part = Part::default();
                        let rp = &mut part.rep;
                        let (a, b) = c.segment(k);
                        let (l, r) = read_range(c.path, a, b)?;
                        let an = analyze(&l, &r, c.rate);
                        let t = &p.tracks[i];
                        let mut tags = Tags::for_track(p, i);
                        // A cover that cannot be used is left out (with a
                        // warning), the album's taking the track's place.
                        if let Some(cv) = tags.cover.clone() {
                            if let Err(e) = cover_usable(&cv) {
                                rp.checks.push(Check::warn(
                                    "cover.read",
                                    format!("{name}: the cover was not used: {e}"),
                                ));
                                tags.cover = None;
                                if !t.cover.trim().is_empty() && !p.album.cover.is_empty() {
                                    let ac = p.resolve(&p.album.cover);
                                    if cover_usable(&ac).is_ok() {
                                        tags.cover = Some(ac);
                                    }
                                }
                            }
                        }
                        // A song cut from a longer track was mastered
                        // with it: the track is on the target, not
                        // each song.
                        let want = if p.master[LEVEL_MODE] >= 0.5
                            || p.master[LEVEL_MATCH] >= 0.5
                            || c.shared[i]
                        {
                            None
                        } else {
                            Some(p.master[LOUDNESS] + t.offset)
                        };
                        rp.checks.extend(on_track(
                            deliver::level_checks(&name, &an, c.ceiling, want),
                            i,
                        ));
                        for line in deliver::platform_notes(&an) {
                            rp.notes.push(format!("{name}: {line}"));
                        }
                        let (ql, qr) = quantize(&l, &r, int_bits, kind, 0x1000 + i as u32);
                        let artist = tags.artist.clone();
                        let picture = if t.cover.is_empty() {
                            album_picture.clone()
                        } else {
                            crate::flac::Picture::from_file(&p.resolve(t.cover.trim()))
                                .ok()
                                .or_else(|| album_picture.clone())
                        };
                        if d.wav || (d.mp3 && can_mp3) {
                            let meta = crate::wav::WavMeta {
                                title: tags.title.clone(),
                                artist: artist.clone(),
                                album: p.album.title.clone(),
                                genre: p.album.genre.clone(),
                                date: tags.date.clone(),
                                comment: p.album.comment.clone(),
                                track: format!("{}/{}", i + 1, n),
                                isrc: tags.isrc.clone(),
                                copyright: p.album.copyright.clone(),
                                description: format!("{}, {}", tags.title, artist),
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
                            let wav = c.dir.join(format!("{name}.wav"));
                            if d.wav {
                                let (fmt, chans) = match bits {
                                    16 => (crate::wav::SampleFormat::Int16, [&ql, &qr]),
                                    32 => (crate::wav::SampleFormat::Float32, [&l, &r]),
                                    _ => (crate::wav::SampleFormat::Int24, [&ql, &qr]),
                                };
                                crate::wav::write_file(
                                    &wav,
                                    c.rate,
                                    &[chans[0], chans[1]],
                                    fmt,
                                    &meta,
                                )
                                .map_err(|e| e.to_string())?;
                            }
                            if d.mp3 && can_mp3 {
                                // MP3 starts from the float master (as AAC and
                                // Opus do), not from the dithered WAV: 24-bit
                                // undithered is far below MP3's own noise.
                                let mp3 = c.dir.join(format!("{name}.mp3"));
                                let src = c.dir.join(format!(".{name}.mp3-source.wav"));
                                let res = crate::wav::write_plain(
                                    &src,
                                    c.rate,
                                    &[&l, &r],
                                    crate::wav::SampleFormat::Int24,
                                )
                                .map_err(|e| e.to_string())
                                .and_then(|_| {
                                    crate::codec::encode_mp3(&src, &mp3, mp3_mode, &tags.id3())
                                });
                                let _ = std::fs::remove_file(&src);
                                match res {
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
                                    Ok((dl, dr)) => rp.checks.push(codec_at(
                                        deliver::codec_check(
                                            &name,
                                            &format!("MP3 {}", d.mp3_mode),
                                            crate::truepeak::true_peak_db(&dl, &dr),
                                            true,
                                        ),
                                        (&dl, &dr, c.rate),
                                        i,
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
                                    rp.checks.push(codec_at(
                                        deliver::codec_check(
                                            &name,
                                            "AAC 256 (as streaming services use)",
                                            crate::truepeak::true_peak_db(&dl, &dr),
                                            false,
                                        ),
                                        (&dl, &dr, c.rate),
                                        i,
                                    ));
                                }
                            }
                            if d.wav {
                                let what = if bits == 32 {
                                    "32-bit float".to_string()
                                } else {
                                    format!("{bits}-bit")
                                };
                                rp.files
                                    .push(file_entry(&wav, &format!("WAV {what} {rate_k} BWF"))?);
                            }
                        }
                        if d.flac {
                            let meta = crate::flac::FlacMeta {
                                vendor: encoder.clone(),
                                tags: tags.vorbis(),
                                picture: picture.clone(),
                            };
                            let bytes = crate::flac::encode(
                                &[to_int(&ql, int_bits), to_int(&qr, int_bits)],
                                c.rate,
                                int_bits,
                                &meta,
                            )?;
                            let f = c.dir.join(format!("{name}.flac"));
                            std::fs::write(&f, bytes).map_err(|e| e.to_string())?;
                            rp.files
                                .push(file_entry(&f, &format!("FLAC {int_bits}-bit {rate_k}"))?);
                        }
                        // The lossy formats start from the float master (no
                        // dither: the codec's own noise is far above it).
                        if d.aac && can_aac {
                            let arate = if c.rate <= 48_000 { c.rate } else { 48_000 };
                            let (al, ar) = if arate != c.rate {
                                crate::src::convert_stereo(&l, &r, c.rate, arate)
                            } else {
                                (l.clone(), r.clone())
                            };
                            let f = c.dir.join(format!("{name}.m4a"));
                            let what = format!("AAC {} kbit/s", d.aac_kbps.clamp(64, 320));
                            let res = tags.mp4(encoder).and_then(|items| {
                                crate::codec::encode_aac(&al, &ar, arate, d.aac_kbps, &items, &f)
                            });
                            match res {
                                Ok(tool) => {
                                    let k = format!("{:.1} kHz", arate as f32 / 1000.0)
                                        .replace(".0 ", " ");
                                    rp.files
                                        .push(file_entry(&f, &format!("M4A {what} {k} ({tool})"))?);
                                    match crate::codec::decode_delivered(&f, arate) {
                                        Ok((dl, dr)) => rp.checks.push(codec_at(
                                            deliver::codec_check(
                                                &name,
                                                &what,
                                                crate::truepeak::true_peak_db(&dl, &dr),
                                                true,
                                            ),
                                            (&dl, &dr, arate),
                                            i,
                                        )),
                                        Err(e) => rp.checks.push(Check::info(
                                            "codec.skip",
                                            format!("{name}: AAC check skipped: {e}"),
                                        )),
                                    }
                                }
                                Err(e) => rp.checks.push(Check::fail(
                                    "aac.encode",
                                    format!("{name}: AAC failed: {e}"),
                                )),
                            }
                        }
                        if d.opus && can_opus {
                            let (ol, or) = if c.rate != 48_000 {
                                crate::src::convert_stereo(&l, &r, c.rate, 48_000)
                            } else {
                                (l.clone(), r.clone())
                            };
                            let f = c.dir.join(format!("{name}.opus"));
                            let what = format!("Opus {} kbit/s", d.opus_kbps.clamp(32, 512));
                            let res = tags.opus().and_then(|cm| {
                                crate::codec::encode_opus(&ol, &or, d.opus_kbps, &cm, &f)
                            });
                            match res {
                                Ok(tool) => {
                                    rp.files.push(file_entry(
                                        &f,
                                        &format!("Ogg {what} 48 kHz ({tool})"),
                                    )?);
                                    match crate::codec::decode_delivered(&f, 48_000) {
                                        Ok((dl, dr)) => rp.checks.push(codec_at(
                                            deliver::codec_check(
                                                &name,
                                                &what,
                                                crate::truepeak::true_peak_db(&dl, &dr),
                                                true,
                                            ),
                                            (&dl, &dr, 48_000),
                                            i,
                                        )),
                                        Err(e) => rp.checks.push(Check::info(
                                            "codec.skip",
                                            format!("{name}: Opus check skipped: {e}"),
                                        )),
                                    }
                                }
                                Err(e) => rp.checks.push(Check::fail(
                                    "opus.encode",
                                    format!("{name}: Opus failed: {e}"),
                                )),
                            }
                        }
                        if d.adm_report {
                            match crate::export::adm_measure(&l, &r, c.rate) {
                                Ok(m) => part.adm.extend(crate::export::adm_checks(&name, &m)),
                                Err(e) => part.adm.push(Check::info(
                                    "adm.skip",
                                    format!("{name}: ADM check skipped: {e}"),
                                )),
                            }
                        }
                        part.rep.rows.push(Row {
                            name: track_title(p, i),
                            start: a as f64 / c.rate as f64,
                            seconds: (b - a) as f64 / c.rate as f64,
                            a: an,
                        });
                        Ok(part)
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
            rep.checks.extend(part.rep.checks);
            rep.notes.extend(part.rep.notes);
            rep.files.extend(part.rep.files);
            rep.rows.extend(part.rep.rows);
            adm_checks.extend(part.adm);
        }
        j0 = j1;
    }
    let _ = c.lengths;
    if c.full && d.album_file {
        prog.set(prog.fraction(), "Writing the album file");
        write_album_file(c, rep, bits, kind, album_picture.clone())?;
    }
    if d.adm_report {
        write_adm(c, rep, bits, adm_checks)?;
    }
    rep.notes.push(
        "Platform levels are approximations of the published reference levels; they change.".into(),
    );
    Ok(())
}

/// The ADM-style report next to the Digital report, and its checks in
/// the Digital report.
fn write_adm(c: &Ctx, rep: &mut Report, bits: u32, checks: Vec<Check>) -> Result<(), String> {
    let p = c.p;
    let mut adm = Report {
        kind: "ADM check".into(),
        album: p.album.title.clone(),
        artist: p.album.artist.clone(),
        created: c.created.to_string(),
        preset: p.preset.clone(),
        ..Default::default()
    };
    adm.settings
        .push(("Master".into(), format!("{bits}-bit {} Hz", c.rate)));
    adm.settings.push((
        "Encoder".into(),
        "ffmpeg AAC 256 kbit/s (fast coder) at 44.1 kHz, standing in for Apple's".into(),
    ));
    if bits >= 24 {
        adm.checks.push(Check::pass(
            "adm.source",
            format!("The masters are {bits}-bit, as Apple Digital Masters asks"),
        ));
    } else {
        adm.checks.push(Check::warn(
            "adm.source",
            "Apple Digital Masters asks for 24-bit masters: set the digital bit depth to 24",
        ));
    }
    if c.rate < 88_200 {
        adm.checks.push(Check::info(
            "adm.rate",
            format!(
                "{} Hz masters are accepted; Apple prefers 88.2 or 96 kHz when the mixes have it",
                c.rate
            ),
        ));
    }
    if checks.is_empty() {
        adm.checks.push(Check::info(
            "adm.skip",
            "No track was checked (ffmpeg with an AAC encoder is needed)",
        ));
    }
    adm.checks.extend(checks.iter().cloned());
    adm.notes.push(crate::export::ADM_NOTE.into());
    adm.write_as(c.dir, "ADM check")
        .map_err(|e| e.to_string())?;
    rep.checks.extend(checks);
    rep.notes.push(
        "ADM check: an approximation of Apple's Digital Masters checks with ffmpeg's AAC encoder (see ADM check.txt)."
            .into(),
    );
    Ok(())
}

/// The whole album as one file: a WAV with markers and a CUE sheet, and
/// a FLAC with a CUESHEET block when FLAC is on.
fn write_album_file(
    c: &Ctx,
    rep: &mut Report,
    bits: u32,
    kind: DitherKind,
    picture: Option<crate::flac::Picture>,
) -> Result<(), String> {
    use crate::export::{album_cue, album_cues, album_cuesheet, AlbumTrack, Tags};
    let p = c.p;
    let d = &p.deliver;
    let stem = safe_name(
        p,
        if p.album.title.trim().is_empty() {
            "Album"
        } else {
            &p.album.title
        },
    );
    let tracks: Vec<AlbumTrack> = c
        .marks
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let t = &p.tracks[i];
            let tags = Tags::for_track(p, i);
            let end = c.marks.get(i + 1).map(|n| n.start).unwrap_or(c.frames);
            AlbumTrack {
                title: tags.title,
                performer: tags.artist,
                isrc: tags.isrc,
                pregap: if i == 0 { 0 } else { m.pregap },
                start: m.start,
                indexes: t
                    .indexes
                    .iter()
                    .map(|s| m.start + (s.max(0.0) * c.rate as f64).round() as u64)
                    .filter(|&x| x > m.start && x < end)
                    .collect(),
            }
        })
        .collect();
    let first = Tags::for_track(p, 0);
    let meta = crate::wav::WavMeta {
        title: p.album.title.clone(),
        artist: p.album.artist.clone(),
        album: p.album.title.clone(),
        genre: p.album.genre.clone(),
        date: first.date.clone(),
        comment: p.album.comment.clone(),
        copyright: p.album.copyright.clone(),
        description: format!("{}, {}, the whole album", p.album.title, p.album.artist),
        originator: "NIRUMASTERLAB".into(),
        origination_date: c.date.into(),
        origination_time: c.time.into(),
        ..Default::default()
    };
    let fmt = if bits == 16 {
        crate::wav::SampleFormat::Int16
    } else {
        crate::wav::SampleFormat::Int24
    };
    let wav_path = c.dir.join(format!("{stem}.wav"));
    let cues = album_cues(&tracks);
    let mut wav = crate::wav::WavWriter::create_with_cues(&wav_path, c.rate, 2, fmt, &meta, &cues)
        .map_err(|e| e.to_string())?;
    let flac_path = c.dir.join(format!("{stem}.flac"));
    let mut flac = if d.flac {
        let mut tags = first.vorbis();
        // Album-level tags only: the tracks are in the cue sheet.
        tags.retain(|(k, _)| {
            !matches!(
                k.as_str(),
                "TITLE"
                    | "TRACKNUMBER"
                    | "TRACKTOTAL"
                    | "ISRC"
                    | "ISWC"
                    | "COMPOSER"
                    | "LYRICIST"
                    | "ITUNESADVISORY"
                    | "ARTIST"
            )
        });
        tags.insert(0, ("TITLE".into(), p.album.title.clone()));
        tags.insert(1, ("ARTIST".into(), p.album.artist.clone()));
        tags.retain(|(_, v)| !v.is_empty());
        let fm = crate::flac::FlacMeta {
            vendor: format!("NIRUMASTERLAB {}", env!("CARGO_PKG_VERSION")),
            tags,
            picture,
        };
        let sheet = album_cuesheet(p, &tracks, c.frames);
        Some(crate::flac::FlacWriter::create(
            &flac_path,
            c.rate,
            bits,
            2,
            &fm,
            Some(&sheet),
        )?)
    } else {
        None
    };
    let mut dith = Dither::new(bits, kind, 0x0a1b_0a1b);
    let mut pos = 0u64;
    while pos < c.frames {
        let end = (pos + (1 << 20)).min(c.frames);
        let (l, r) = read_range(c.path, pos, end)?;
        let mut ql = Vec::with_capacity(l.len());
        let mut qr = Vec::with_capacity(l.len());
        for (a, b) in l.iter().zip(&r) {
            let (x, y) = dith.tick(*a, *b);
            ql.push(x);
            qr.push(y);
        }
        wav.write(&[&ql, &qr]).map_err(|e| e.to_string())?;
        if let Some(f) = flac.as_mut() {
            f.write(&[&to_int(&ql, bits), &to_int(&qr, bits)])?;
        }
        pos = end;
    }
    wav.finish().map_err(|e| e.to_string())?;
    let rate_k = format!("{:.1} kHz", c.rate as f32 / 1000.0).replace(".0 ", " ");
    rep.files.push(file_entry(
        &wav_path,
        &format!("WAV {bits}-bit {rate_k}, the whole album with markers"),
    )?);
    let cue_path = c.dir.join(format!("{stem}.cue"));
    std::fs::write(
        &cue_path,
        album_cue(p, &format!("{stem}.wav"), c.rate, &tracks),
    )
    .map_err(|e| e.to_string())?;
    rep.files
        .push(file_entry(&cue_path, "CUE sheet for the album WAV")?);
    if let Some(f) = flac {
        f.finish()?;
        rep.files.push(file_entry(
            &flac_path,
            &format!("FLAC {bits}-bit {rate_k}, the whole album with a CUESHEET"),
        )?);
    }
    // Read the markers back.
    match crate::wav::read_cues(&wav_path) {
        Ok(back) if back == cues => rep.checks.push(Check::pass(
            "album.markers",
            format!("The album file's {} markers read back", back.len()),
        )),
        Ok(_) => rep.checks.push(Check::fail(
            "album.markers",
            "The album file's markers did not read back as written",
        )),
        Err(e) => rep.checks.push(Check::fail(
            "album.markers",
            format!("The album file's markers do not read back: {e}"),
        )),
    }
    if c.rate != 44_100 {
        rep.notes.push(format!(
            "{stem}.cue: CUE times are in CD frames (1/75 s), so at {} Hz they are rounded to the nearest 13.3 ms; the WAV markers and the FLAC CUESHEET are exact.",
            c.rate
        ));
    }
    Ok(())
}

/// A range of one program as a WAV (see `Selection::Range`).
fn write_range(
    c: &Ctx,
    o: Out,
    k: usize,
    a: f64,
    b: f64,
    spans: &[crate::timeline::Span],
    rep: &mut Report,
) -> Result<(), String> {
    let p = c.p;
    // A time on the timeline as a frame of this program: through the
    // last rendered track that starts (its gap included) before it.
    let frame_at = |t: f64| -> u64 {
        let mut best: Option<(usize, usize)> = None;
        for (pos, &(i, phantom)) in c.order.iter().enumerate() {
            if phantom {
                continue;
            }
            let from = if i == 0 { 0.0 } else { spans[i].pregap };
            if best.is_none() || from <= t {
                best = Some((pos, i));
            }
        }
        let Some((pos, i)) = best else {
            return 0;
        };
        let f = c.marks[pos].audio as f64 + (t - spans[i].start) * c.rate as f64;
        (f.round().max(0.0) as u64).min(c.frames)
    };
    let fa = frame_at(a);
    let fb = frame_at(b).max(fa);
    if fb <= fa {
        return Err("the range is empty".into());
    }
    let (mut l, mut r) = read_range(c.path, fa, fb)?;
    // A short fade (2 ms, raised cosine) where the cut is inside the
    // music, so the bounce does not click.
    let fade = ((c.rate as f64 * 0.002) as usize).min(l.len() / 2);
    for j in 0..fade {
        let g = 0.5 - 0.5 * (std::f32::consts::PI * (j as f32 + 0.5) / fade as f32).cos();
        if fa > 0 {
            l[j] *= g;
            r[j] *= g;
        }
        if fb < c.frames {
            let e = l.len() - 1 - j;
            l[e] *= g;
            r[e] *= g;
        }
    }
    let bits = match o {
        Out::Digital if p.deliver.digital_bits <= 16 => 16,
        Out::Cd => 16,
        _ => 24,
    };
    let (ql, qr) = quantize(
        &l,
        &r,
        bits,
        dither_kind(&p.master, bits),
        0x7000 + k as u32,
    );
    let an = analyze(&l, &r, c.rate);
    let label = |t: f64| clock(t).replace(':', ".");
    let name = format!("{} {} to {}", o.name(), label(a), label(b));
    let f = c.dir.join(format!("{name}.wav"));
    let meta = crate::wav::WavMeta {
        title: format!("{}, {} to {}", p.album.title, clock(a), clock(b)),
        artist: p.album.artist.clone(),
        album: p.album.title.clone(),
        description: format!("{} bounce, {} to {}", o.name(), clock(a), clock(b)),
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
    let fmt = if bits == 16 {
        crate::wav::SampleFormat::Int16
    } else {
        crate::wav::SampleFormat::Int24
    };
    crate::wav::write_file(&f, c.rate, &[&ql, &qr], fmt, &meta).map_err(|e| e.to_string())?;
    rep.checks
        .extend(deliver::level_checks(&name, &an, c.ceiling, None));
    rep.files.push(file_entry(
        &f,
        &format!("WAV {bits}-bit {} Hz, {} range", c.rate, o.name()),
    )?);
    rep.rows.push(Row {
        name,
        start: a,
        seconds: (fb - fa) as f64 / c.rate as f64,
        a: an,
    });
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
        rep.checks.extend(on_track(
            deliver::level_checks(&format!("Track {}", i + 1), &an, c.ceiling, None),
            i,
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
    if d.plant_docs {
        // PQ sheet, ISRC list and label copy for the plant.
        let extra = crate::plantdocs::PlantExtra {
            ddp_md5: crate::md5::file_hex(&bin).unwrap_or_default(),
            created: c.date.to_string(),
            ..Default::default()
        };
        match crate::plantdocs::write_plant_docs(&c.dir.join("Plant"), &disc, p, &extra) {
            Ok(files) => {
                for f in files {
                    if let Ok(e) = file_entry(&f, "plant document") {
                        rep.files.push(FileEntry {
                            name: format!("Plant/{}", e.name),
                            ..e
                        });
                    }
                }
            }
            Err(e) => rep.checks.push(Check::warn(
                "plant.docs",
                format!("Plant documents not written: {e}"),
            )),
        }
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
    let (limits, max) = if tape {
        let m = deliver::tape_side_seconds(&d.tape_kind);
        ((m, m), m)
    } else {
        let l = deliver::vinyl_side_limits(d.vinyl_size, d.vinyl_rpm);
        (l, l.1)
    };
    // Sides hold whole tracks (0.60): the songs of a track with markers
    // stay on one side, the track never cut.
    let mut groups: Vec<(usize, f64, String)> = Vec::new();
    for i in 0..n {
        match groups.last_mut() {
            Some(g) if c.source[i] == g.0 => g.1 += secs[i],
            _ => groups.push((c.source[i], secs[i], p.tracks[i].side.clone())),
        }
    }
    let glens: Vec<f64> = groups.iter().map(|g| g.1).collect();
    let gexplicit: Vec<String> = groups.iter().map(|g| g.2.clone()).collect();
    let gsides = deliver::split_sides(&glens, &gexplicit, 2, max);
    let sides: Vec<String> = (0..n)
        .map(|i| {
            let g = groups.iter().position(|g| g.0 == c.source[i]).unwrap_or(0);
            gsides.get(g).cloned().unwrap_or_else(|| "A".into())
        })
        .collect();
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
        let mut layout = Vec::new();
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
            layout.push((i, start, len));
            rep.rows.push(Row {
                name: format!("{side}{}: {}", tracks.len(), track_title(p, i)),
                start,
                seconds: len,
                a: track_an[i].clone(),
            });
        }
        sheet.push('\n');
        let mut checks = if tape {
            let loss = tape_hf_loss(&l, &r, c.rate);
            deliver::tape_checks(side, seconds, &d.tape_kind, &an, loss)
        } else {
            deliver::vinyl_checks(side, seconds, limits, &an, &tracks)
        };
        // 0.60: the places in side time, with the track each lies in.
        for ch in checks.iter_mut() {
            crate::checks::place(&mut ch.at, &layout);
        }
        rep.checks.extend(checks);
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

    /// 0.60: the reports say where, list the mixes' problem spots, and
    /// the suggested fixes (as `--fix-spots` makes them) render.
    #[test]
    fn reports_say_where_and_fix_spots() {
        let dir = std::env::temp_dir().join(format!("nmlab-where-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = demo(&dir, 2, 12.0);
        // Song 2: an anti-phase part from 4 to 7 s.
        let (mut l, mut r) = crate::presets::test_mix(44100.0, 13.0);
        for i in 4 * 44100..7 * 44100 {
            let v = 0.3 * (i as f32 * 0.07).sin() * (i as f32 * 0.0013).sin();
            l[i] += v;
            r[i] -= v;
        }
        let f = dir.join("mixes/1.wav");
        crate::wav::write_file(
            &f,
            44100,
            &[&l, &r],
            crate::wav::SampleFormat::Int24,
            &Default::default(),
        )
        .unwrap();
        p.deliver.vinyl = true;
        p.deliver.cd = false;
        // Both on side A: places name their track.
        for t in p.tracks.iter_mut() {
            t.side = "A".into();
        }
        let prog = Progress::default();
        let out = render(&p, &prog).unwrap();
        let text = std::fs::read_to_string(out.folder.join("Vinyl/Report.txt")).unwrap();
        assert!(text.contains("PROBLEM SPOTS (IN THE MIXES)"), "{text}");
        assert!(text.contains("Song 2"), "{text}");
        assert!(
            text.contains("Out of phase") || text.contains("out of phase"),
            "{text}"
        );
        assert!(
            text.contains("[WARN] Side A: out of phase moments"),
            "{text}"
        );
        // The places: in side time, with the track they lie in.
        assert!(text.contains("         at 0:1"), "{text}");
        assert!(text.contains(", track 2 at 0:0"), "{text}");
        let html = std::fs::read_to_string(out.folder.join("Vinyl/Report.html")).unwrap();
        assert!(html.contains("<ul class=\"at\">"));
        // Fixing the spots (FIX ALL, --fix-spots) and rendering again.
        let added = crate::spots::fix_project(&mut p).unwrap();
        assert!(
            added
                .iter()
                .any(|(i, f)| *i == 1 && f.start < 4.5 && f.end > 6.5),
            "{added:?}"
        );
        assert!(crate::spots::fix_project(&mut p).unwrap().is_empty());
        let out = render(&p, &prog).unwrap();
        let text = std::fs::read_to_string(out.folder.join("Vinyl/Report.txt")).unwrap();
        assert!(text.contains("Fix made: "), "{text}");
        assert!(!text.contains("[WARN] Side A: out of phase"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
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
            "CD/Plant/PQ-Sheet.pdf",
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

    #[test]
    fn safe_ascii_names() {
        for (a, b) in [
            ("01 The Hill of Čachtice", "01 The Hill of Cachtice"),
            ("1. Åsa Ödlund - Svart källa", "1. Asa Odlund - Svart kalla"),
            (
                "Ærø Œuvre Straße Łódź Țară",
                "AEro OEuvre Strasse Lodz Tara",
            ),
            ("Ørn 日本 ok", "Orn ok"),
            ("日本", "Untitled"),
        ] {
            assert_eq!(fold_name(a), b);
        }
        let mut p = Project::default();
        assert_eq!(safe_name(&p, "Nacht/und: Nebel"), "Nacht und Nebel");
        assert_eq!(safe_name(&p, "Čachtice"), "Cachtice");
        p.deliver.ascii_names = false;
        assert_eq!(safe_name(&p, "Čachtice"), "Čachtice");
    }

    #[test]
    fn name_templates() {
        let f = |n: u32, title: &str| NameFields {
            number: n,
            title: title.into(),
            artist: "Åsa Ödlund".into(),
            album: "Mörkt/ljus".into(),
            isrc: "SEABC2600001".into(),
            year: "2026".into(),
            side: "B".into(),
            catalog: "MÄRK-001".into(),
        };
        // The default gives 0.12's names exactly.
        let long = "Ä".repeat(150);
        for (n, t) in [
            (1, "Song 1"),
            (12, "Svart katedral"),
            (3, ""),
            (4, "a/b:c*d?"),
            (5, ". x"),
            (6, "..."),
            (7, "  två   ord  "),
            (100, long.as_str()),
        ] {
            let want = format!("{:02} {}", n, file_name(t));
            assert_eq!(name_from_template("{n} {title}", &f(n, t)), want);
            assert_eq!(name_from_template("", &f(n, t)), want);
        }
        let x = f(3, "Svart \"katedral\"");
        assert_eq!(
            name_from_template("{nn}. {artist} - {title}", &x),
            "3. Åsa Ödlund - Svart katedral"
        );
        assert_eq!(
            name_from_template("{album} {side}{n} {isrc} {year} {catalog}", &x),
            "Mörkt ljus B03 SEABC2600001 2026 MÄRK-001"
        );
        // Unknown placeholders stay, an open brace stays, empty fields
        // leave no double spaces.
        assert_eq!(
            name_from_template("{n} {foo} {title}", &x),
            "03 {foo} Svart katedral"
        );
        assert_eq!(name_from_template("{n} {title", &x), "03 {title");
        let mut e = x.clone();
        e.artist.clear();
        assert_eq!(
            name_from_template("{n} {artist} {title}", &e),
            "03 Svart katedral"
        );
        assert_eq!(name_from_template("{artist}", &e), "Untitled");
        assert_eq!(name_from_template("../{title}/..", &x), "Svart katedral");
        let big = name_from_template("{title}{title}", &f(1, &long));
        assert!(
            big.len() <= 200 && big.chars().all(|c| c == 'Ä'),
            "{}",
            big.len()
        );
        // Repeats get a number.
        let mut p = Project::default();
        for _ in 0..3 {
            p.tracks.push(Track {
                file: "x.wav".into(),
                title: "Same".into(),
                ..Default::default()
            });
        }
        p.deliver.name_template = "{title}".into();
        assert_eq!(
            track_names(&p, &[0, 1, 2]),
            vec!["Same", "Same (2)", "Same (3)"]
        );
    }

    /// A real 2x3 RGB PNG (from the FLAC tests), and the same with the
    /// width changed (to tell the track cover from the album's).
    fn png(width: u8) -> Vec<u8> {
        let mut v = vec![
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x03, 0x08, 0x02, 0x00, 0x00,
            0x00, 0x36, 0x88, 0x49, 0xd6, 0x00, 0x00, 0x00, 0x11, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x44, 0x60, 0x02, 0x4e, 0x03, 0x00, 0x3e, 0xd6,
            0x05, 0xfb, 0x58, 0x82, 0xcf, 0x46, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44,
            0xae, 0x42, 0x60, 0x82,
        ];
        v[19] = width;
        v
    }

    fn ffprobe(path: &Path) -> String {
        let o = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "format_tags:stream_tags:stream=codec_name,codec_type,sample_rate:stream_disposition=attached_pic",
                "-of",
                "flat",
            ])
            .arg(path)
            .stdin(std::process::Stdio::null())
            .output();
        o.map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    }

    /// CPU time of this process and its children (seconds).
    fn cpu_seconds() -> (f64, f64) {
        let get = |who| {
            let mut u: libc::rusage = unsafe { std::mem::zeroed() };
            unsafe { libc::getrusage(who, &mut u) };
            let t = |v: libc::timeval| v.tv_sec as f64 + v.tv_usec as f64 / 1e6;
            t(u.ru_utime) + t(u.ru_stime)
        };
        (get(libc::RUSAGE_SELF), get(libc::RUSAGE_CHILDREN))
    }

    /// Every 0.13 export at once with Swedish metadata: names from a
    /// template, extended tags in WAV, FLAC, MP3, M4A and Opus (read back
    /// with our readers and ffprobe), per-track covers, the album file
    /// with its markers, CUE sheet and FLAC CUESHEET, and the ADM check.
    #[test]
    fn renders_every_export_with_swedish_metadata() {
        let dir = std::env::temp_dir().join(format!("nmlab-exports-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let secs = if cfg!(debug_assertions) { 4.0 } else { 20.0 };
        let mut p = demo(&dir, 3, secs);
        std::fs::write(dir.join("album.png"), png(2)).unwrap();
        std::fs::write(dir.join("track.png"), png(4)).unwrap();
        let a = &mut p.album;
        a.title = "Mörkt ljus".into();
        a.artist = "Åsa Ödlund".into();
        a.genre = "Doom".into();
        a.year = "2026".into();
        a.release_date = "2026-12-24".into();
        a.label = "Märkligt Skivbolag".into();
        a.catalog = "MÄRK-001".into();
        a.publisher = "Förlaget Åt".into();
        a.p_line = "2026 Märkligt Skivbolag".into();
        a.copyright = "2026 Åsa Ödlund".into();
        a.cover = "album.png".into();
        let t = &mut p.tracks[0];
        t.title = "Svart källa".into();
        t.composer = "Örjan Ström".into();
        t.lyricist = "Ärla Ås".into();
        t.iswc = "T-034.524.680-1".into();
        t.explicit = true;
        t.cover = "track.png".into();
        t.indexes = vec![1.0];
        p.tracks[1].publisher = "Egen Förläggare".into();
        // A missing track cover: a warning, and the album's instead.
        p.tracks[1].cover = "missing.png".into();
        let d = &mut p.deliver;
        d.cd = false;
        d.aac = true;
        d.opus = true;
        d.album_file = true;
        d.adm_report = true;
        d.name_template = "{nn}. {artist} - {title}".into();
        // The names as typed (0.60 writes plain ASCII names by default).
        d.ascii_names = false;
        let prog = Progress::default();
        let (c0, k0) = cpu_seconds();
        let out = render(&p, &prog).unwrap();
        let (c1, k1) = cpu_seconds();
        eprintln!(
            "all exports: {:.1} s of audio, wall {:.2} s, CPU here {:.2} s, in tools {:.2} s: {:.1}x realtime per CPU second",
            out.audio_seconds,
            out.wall_seconds,
            c1 - c0,
            k1 - k0,
            out.audio_seconds / ((c1 - c0) + (k1 - k0))
        );
        let dg = out.folder.join("Digital");
        let stem = "1. Åsa Ödlund - Svart källa";
        let have_aac = crate::codec::ffmpeg_has_aac();
        let have_opus = crate::codec::ffmpeg_has_opus();
        let have_mp3 = crate::codec::have_lame() || crate::codec::ffmpeg_has_mp3();
        for f in [
            format!("{stem}.wav"),
            format!("{stem}.flac"),
            "2. Åsa Ödlund - Song 2.wav".into(),
            "Mörkt ljus.wav".into(),
            "Mörkt ljus.cue".into(),
            "Mörkt ljus.flac".into(),
            "ADM check.txt".into(),
            "ADM check.html".into(),
        ] {
            assert!(dg.join(&f).exists(), "{f} missing");
        }
        // WAV: INFO and bext.
        let w = crate::wav::read_info(&dg.join(format!("{stem}.wav"))).unwrap();
        assert_eq!(w.meta.title, "Svart källa");
        assert_eq!(w.meta.artist, "Åsa Ödlund");
        assert_eq!(w.meta.album, "Mörkt ljus");
        assert_eq!(w.meta.date, "2026-12-24");
        assert_eq!(w.meta.copyright, "2026 Åsa Ödlund");
        assert_eq!(w.meta.isrc, "SEABC2600001");
        // FLAC: the Vorbis comments and the track's own cover.
        let fi = crate::flac::read_info(&std::fs::read(dg.join(format!("{stem}.flac"))).unwrap())
            .unwrap();
        let tag = |k: &str| {
            fi.tags
                .iter()
                .find(|(a, _)| a == k)
                .map(|(_, b)| b.clone())
                .unwrap_or_default()
        };
        for (k, v) in [
            ("TITLE", "Svart källa"),
            ("ALBUM", "Mörkt ljus"),
            ("ALBUMARTIST", "Åsa Ödlund"),
            ("DATE", "2026-12-24"),
            ("COMPOSER", "Örjan Ström"),
            ("LYRICIST", "Ärla Ås"),
            ("PUBLISHER", "Förlaget Åt"),
            ("LABEL", "Märkligt Skivbolag"),
            ("CATALOGNUMBER", "MÄRK-001"),
            ("BARCODE", "0123456789012"),
            ("ISRC", "SEABC2600001"),
            ("ISWC", "T-034.524.680-1"),
            ("COPYRIGHT", "2026 Åsa Ödlund"),
            ("PRODUCEDNOTICE", "2026 Märkligt Skivbolag"),
            ("ITUNESADVISORY", "1"),
        ] {
            assert_eq!(tag(k), v, "{k}");
        }
        assert_eq!(fi.picture.as_ref().map(|x| x.1), Some(4));
        let f2 =
            crate::flac::read_info(&std::fs::read(dg.join("2. Åsa Ödlund - Song 2.flac")).unwrap())
                .unwrap();
        assert_eq!(f2.picture.as_ref().map(|x| x.1), Some(2));
        assert!(f2
            .tags
            .contains(&("PUBLISHER".into(), "Egen Förläggare".into())));
        assert!(!f2.tags.iter().any(|(k, _)| k == "ITUNESADVISORY"));
        // MP3: ID3v2.3.
        if have_mp3 {
            let b = std::fs::read(dg.join(format!("{stem}.mp3"))).unwrap();
            let fr = crate::decode::id3_frames(&b);
            let get = |id: &str| {
                fr.iter()
                    .find(|(i, _)| i == id)
                    .map(|(_, b)| crate::decode::id3_text(b))
                    .unwrap_or_default()
            };
            assert_eq!(get("TIT2"), "Svart källa");
            assert_eq!(get("TCOM"), "Örjan Ström");
            assert_eq!(get("TEXT"), "Ärla Ås");
            assert_eq!(get("TPUB"), "Förlaget Åt");
            assert_eq!(get("TDAT"), "2412");
            assert!(fr
                .iter()
                .any(|(i, b)| i == "TXXX" && String::from_utf8_lossy(b).contains("LABEL")));
            let apic = &fr.iter().find(|(i, _)| i == "APIC").unwrap().1;
            assert!(apic.windows(4).any(|w| w == [0, 0, 0, 4]));
        }
        // M4A: the iTunes atoms, also as ffprobe sees them.
        if have_aac {
            let m4a = dg.join(format!("{stem}.m4a"));
            let items = crate::mp4tag::read(&std::fs::read(&m4a).unwrap()).unwrap();
            let t = |k: &str| {
                crate::mp4tag::text(&items, k)
                    .unwrap_or_default()
                    .to_string()
            };
            assert_eq!(t("©nam"), "Svart källa");
            assert_eq!(t("©ART"), "Åsa Ödlund");
            assert_eq!(t("aART"), "Åsa Ödlund");
            assert_eq!(t("©alb"), "Mörkt ljus");
            assert_eq!(t("©day"), "2026-12-24");
            assert_eq!(t("©wrt"), "Örjan Ström");
            assert_eq!(t("cprt"), "2026 Åsa Ödlund");
            assert_eq!(t("----:com.apple.iTunes:LABEL"), "Märkligt Skivbolag");
            assert_eq!(t("----:com.apple.iTunes:ISRC"), "SEABC2600001");
            assert_eq!(t("----:com.apple.iTunes:LYRICIST"), "Ärla Ås");
            assert!(items
                .iter()
                .any(|i| i.key == "trkn" && i.value == crate::mp4tag::Value::Pair(1, 3)));
            assert!(items.iter().any(|i| i.key == "rtng"));
            assert!(items
                .iter()
                .any(|i| i.key == "covr" && i.value == crate::mp4tag::Value::Image(png(4))));
            let probe = ffprobe(&m4a);
            for want in [
                "Svart källa",
                "Märkligt Skivbolag",
                "Örjan Ström",
                "SEABC2600001",
                "attached_pic=1",
                "codec_name=\"aac\"",
                "sample_rate=\"48000\"",
            ] {
                assert!(probe.contains(want), "{want} in {probe}");
            }
        }
        // Opus: the comments and the cover as METADATA_BLOCK_PICTURE.
        if have_opus {
            let op = dg.join(format!("{stem}.opus"));
            let (_, cm) = crate::opustag::read(&std::fs::read(&op).unwrap()).unwrap();
            let get = |k: &str| {
                cm.iter()
                    .find(|(a, _)| a == k)
                    .map(|(_, b)| b.clone())
                    .unwrap_or_default()
            };
            assert_eq!(get("TITLE"), "Svart källa");
            assert_eq!(get("LABEL"), "Märkligt Skivbolag");
            assert_eq!(get("ITUNESADVISORY"), "1");
            let pic = crate::opustag::unbase64(&get("METADATA_BLOCK_PICTURE")).unwrap();
            assert_eq!(&pic[..4], &[0, 0, 0, 3]);
            assert!(pic.ends_with(&png(4)));
            let probe = ffprobe(&op);
            for want in [
                "Svart källa",
                "Mörkt ljus",
                "codec_name=\"opus\"",
                "attached_pic=1",
            ] {
                assert!(probe.contains(want), "{want} in {probe}");
            }
        }
        // The album file: markers, CUE sheet and the FLAC CUESHEET.
        let cues = crate::wav::read_cues(&dg.join("Mörkt ljus.wav")).unwrap();
        assert_eq!(cues.len(), 4, "{cues:?}");
        assert_eq!(cues[0].label, "01 Svart källa");
        assert!(cues[1].label.contains("index 2"));
        assert_eq!(cues[1].frame - cues[0].frame, 48_000);
        let cue = std::fs::read_to_string(dg.join("Mörkt ljus.cue")).unwrap();
        assert!(cue.contains("FILE \"Mörkt ljus.wav\" WAVE"), "{cue}");
        assert!(cue.contains("TITLE \"Svart källa\""), "{cue}");
        assert!(cue.contains("ISRC SEABC2600001"), "{cue}");
        assert!(cue.contains("  TRACK 03 AUDIO"), "{cue}");
        let fl = std::fs::read(dg.join("Mörkt ljus.flac")).unwrap();
        let sheet = crate::flac::read_cuesheet(&fl).unwrap().unwrap();
        assert_eq!(sheet.tracks.len(), 3);
        for (t, c) in sheet
            .tracks
            .iter()
            .zip(cues.iter().filter(|c| !c.label.contains("index")))
        {
            let i1 = t.indexes.iter().find(|x| x.0 == 1).unwrap().1;
            assert_eq!(t.offset + i1, c.frame);
        }
        let aw = crate::decode::decode_file(&dg.join("Mörkt ljus.wav")).unwrap();
        let af = crate::decode::decode_file(&dg.join("Mörkt ljus.flac")).unwrap();
        assert_eq!(aw.channels, af.channels);
        assert_eq!(sheet.lead_out, aw.channels[0].len() as u64);
        // The reports.
        let digital = out.reports.iter().find(|r| r.kind == "Digital").unwrap();
        assert!(digital
            .checks
            .iter()
            .any(|c| c.code == "album.markers" && c.level == crate::checks::Level::Pass));
        let msgs: Vec<&str> = digital.checks.iter().map(|c| c.message.as_str()).collect();
        if have_aac {
            assert!(
                msgs.iter().any(|m| m.contains("AAC 256 kbit/s decodes")),
                "{msgs:#?}"
            );
            assert!(msgs.iter().any(|m| m.contains("codec error")), "{msgs:#?}");
        }
        if have_opus {
            assert!(
                msgs.iter().any(|m| m.contains("Opus 160 kbit/s decodes")),
                "{msgs:#?}"
            );
        }
        assert!(digital
            .checks
            .iter()
            .any(|c| c.code == "cover.read" && c.message.contains("Song 2")));
        if have_aac {
            let items =
                crate::mp4tag::read(&std::fs::read(dg.join("2. Åsa Ödlund - Song 2.m4a")).unwrap())
                    .unwrap();
            assert!(items
                .iter()
                .any(|i| i.key == "covr" && i.value == crate::mp4tag::Value::Image(png(2))));
        }
        let adm = std::fs::read_to_string(dg.join("ADM check.txt")).unwrap();
        assert!(adm.contains("approximation"), "{adm}");
        let sums = std::fs::read_to_string(dg.join("checksums.md5")).unwrap();
        assert!(sums.contains("Mörkt ljus.flac") && sums.contains(".opus") == have_opus);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn samples(path: &Path) -> Vec<Vec<f32>> {
        crate::decode::decode_file(path).unwrap().channels
    }

    /// A selection of tracks gives the album's own files for them (album
    /// level, crossfades with the neighbours that are not written), and a
    /// range gives the program cut to it.
    #[test]
    fn selections_match_the_album() {
        let dir = std::env::temp_dir().join(format!("nmlab-sel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = demo(&dir, 4, 4.0);
        p.master[LEVEL_MATCH] = 1.0;
        p.deliver.cd = true;
        p.deliver.ddp = false;
        p.deliver.mp3 = false;
        p.deliver.flac = false;
        p.tracks[3].marker = -0.5;
        let prog = Progress::default();
        let full = render(&p, &prog).unwrap();
        let d0 = full.folder.join("Digital");
        // Track 2 is crossfaded into track 3 (index 2 has the crossfade).
        let sel = render_selection(&p, &Selection::Tracks(vec![1, 2]), &prog).unwrap();
        assert!(sel.folder.starts_with(&full.folder));
        assert!(sel
            .folder
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("Selection "));
        let d1 = sel.folder.join("Digital");
        for f in ["02 Song 2.wav", "03 Song 3.wav"] {
            assert_eq!(samples(&d0.join(f)), samples(&d1.join(f)), "{f}");
        }
        assert!(!d1.join("01 Song 1.wav").exists());
        assert!(!d1.join("04 Song 4.wav").exists());
        assert!(!sel.folder.join("CD").exists());
        // The last track alone (its CD marker moves its start into the gap).
        let sel = render_selection(&p, &Selection::Tracks(vec![3]), &prog).unwrap();
        assert_eq!(
            samples(&d0.join("04 Song 4.wav")),
            samples(&sel.folder.join("Digital/04 Song 4.wav"))
        );
        // A range inside track 1 (it starts after its 2 s gap).
        let sel = render_selection(
            &p,
            &Selection::Range {
                start: 3.0,
                end: 4.5,
            },
            &prog,
        )
        .unwrap();
        let rep = &sel.reports[0];
        assert_eq!(rep.kind, "Selection");
        let dname = "Digital 0.03.000 to 0.04.500.wav";
        let cname = "CD 0.03.000 to 0.04.500.wav";
        let r = crate::decode::decode_file(&sel.folder.join(dname)).unwrap();
        assert_eq!(r.channels[0].len(), 72_000);
        assert_eq!(r.rate, 48_000);
        let c = crate::decode::decode_file(&sel.folder.join(cname)).unwrap();
        assert_eq!((c.rate, c.bits), (44_100, 16));
        assert!((c.channels[0].len() as i64 - 66_150).abs() <= 1);
        // The same samples as the album's track file (other dither, a
        // 2 ms fade at the cuts).
        let t1 = samples(&d0.join("01 Song 1.wav"));
        let at = 48_000; // 3 s on the timeline is 1 s into track 1
        let mut worst = 0.0f32;
        for i in 200..72_000 - 200 {
            worst = worst.max((t1[0][at + i] - r.channels[0][i]).abs());
        }
        assert!(worst < 1e-5, "{worst}");
        assert!(render_selection(&p, &Selection::Tracks(vec![9]), &prog).is_err());
        assert!(render_selection(
            &p,
            &Selection::Range {
                start: 5.0,
                end: 5.0
            },
            &prog
        )
        .is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The EP of the owner's job, short: two continuous files holding two
    /// songs each, split by track markers (0.60).
    pub(crate) fn ep(dir: &Path, a: f32, b: f32) -> Project {
        std::fs::create_dir_all(dir.join("mixes")).unwrap();
        let mut p = Project::default();
        p.album.title = "Čachtice".into();
        p.album.artist = "Funeral Curse".into();
        p.album.year = "2026".into();
        p.album.genre = "Black Metal".into();
        let songs = [
            ("The Hill of Čachtice", "Blood for the Countess"),
            ("Nacht und Nebel", "The Black Mist"),
        ];
        for (k, (lens, (t1, t2))) in [[a, 3.6], [b, 3.2]].iter().zip(songs).enumerate() {
            let (l, r, _) = crate::presets::test_songs(44100.0, lens);
            let f = dir.join(format!("mixes/Side {}.wav", ["A", "B"][k]));
            crate::wav::write_file(
                &f,
                44100,
                &[&l, &r],
                crate::wav::SampleFormat::Int24,
                &Default::default(),
            )
            .unwrap();
            p.tracks.push(Track {
                file: f.to_string_lossy().to_string(),
                title: t1.into(),
                markers: vec![crate::project::TrackMarker {
                    at: lens[0] as f64,
                    title: t2.into(),
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        p.deliver.digital_rate = 44100;
        p.path = Some(dir.join("ep.nmlab"));
        p
    }

    fn cue_starts(cue: &str) -> Vec<u32> {
        cue.lines()
            .filter_map(|l| l.trim().strip_prefix("INDEX 01 "))
            .map(|m| {
                let v: Vec<u32> = m.split(':').map(|x| x.parse().unwrap()).collect();
                (v[0] * 60 + v[1]) * 75 + v[2]
            })
            .collect()
    }

    /// The largest sample-to-sample step in `x[a..b]` (both channels).
    fn max_step(x: &[Vec<f32>], a: usize, b: usize) -> f32 {
        let mut m = 0.0f32;
        for c in x {
            for k in a.max(1)..b.min(c.len()) {
                m = m.max((c[k] - c[k - 1]).abs());
            }
        }
        m
    }

    /// Track markers: one master per file, cut into songs sample exact
    /// for the files (the songs join back into the unsplit master bit for
    /// bit, with no step at the join), CD tracks on the markers' frames,
    /// vinyl and tape sides whole with the songs in the timing sheet,
    /// tags in full Unicode and plain ASCII file names.
    #[test]
    fn track_markers_cut_songs_from_one_master() {
        let dir = std::env::temp_dir().join(format!("nmlab-songs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (a, b) = (6.477f32, 5.950f32);
        let mut p = ep(&dir, a, b);
        p.deliver.vinyl = true;
        p.deliver.tape = true;
        p.deliver.mp3 = crate::codec::have_lame() || crate::codec::ffmpeg_has_mp3();
        p.deliver.digital_bits = 32;
        let prog = Progress::default();
        let out = render(&p, &prog).unwrap();
        let root = out.folder.clone();
        assert!(
            root.ends_with("Deliverables/Cachtice"),
            "{}",
            root.display()
        );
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
        // The same album unsplit, for the comparisons.
        let mut whole = p.clone();
        for t in &mut whole.tracks {
            t.markers.clear();
        }
        whole.album.title = "Whole".into();
        let w = render(&whole, &prog).unwrap();
        let dec = |f: &Path| crate::decode::decode_file(f).unwrap().channels;
        for (k, (first, second, at)) in [(names[0], names[1], a), (names[2], names[3], b)]
            .into_iter()
            .enumerate()
        {
            let one = dec(&root.join(format!("Digital/{first}.wav")));
            let two = dec(&root.join(format!("Digital/{second}.wav")));
            // Sample exact: the first song ends on the marker.
            assert_eq!(
                one[0].len(),
                (at as f64 * 44100.0).round() as usize,
                "{first}"
            );
            let unsplit = dec(&w.folder.join(format!(
                "Digital/{}.wav",
                ["01 The Hill of Cachtice", "02 Nacht und Nebel"][k]
            )));
            for c in 0..2 {
                let mut joined = one[c].clone();
                joined.extend_from_slice(&two[c]);
                assert!(joined == unsplit[c], "{first} + {second} is not the master");
            }
            // No click at the join: the step there is no larger than the
            // steps in the 50 ms around it.
            let n = one[0].len();
            let joined: Vec<Vec<f32>> = (0..2)
                .map(|c| [one[c].as_slice(), two[c].as_slice()].concat())
                .collect();
            let around = max_step(&joined, n - 2205, n - 1).max(max_step(&joined, n + 1, n + 2205));
            let at_join = max_step(&joined, n, n + 1);
            assert!(at_join <= around, "join step {at_join} against {around}");
            for f in [&one, &two] {
                let dc = f[0].iter().sum::<f32>() / f[0].len() as f32;
                assert!(dc.abs() < 1e-3, "DC {dc}");
            }
        }
        // 24-bit (dithered) songs join without a click too.
        let flac = |n: &str| dec(&root.join(format!("Digital/{n}.flac")));
        let (one, two) = (flac(names[0]), flac(names[1]));
        let n = one[0].len();
        let joined: Vec<Vec<f32>> = (0..2)
            .map(|c| [one[c].as_slice(), two[c].as_slice()].concat())
            .collect();
        let around = max_step(&joined, n - 2205, n - 1).max(max_step(&joined, n + 1, n + 2205));
        assert!(max_step(&joined, n, n + 1) <= around);
        // Tags in full Unicode.
        let bytes = std::fs::read(root.join(format!("Digital/{}.flac", names[0]))).unwrap();
        let info = crate::flac::read_info(&bytes).unwrap();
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
        assert_eq!(tag("TRACKNUMBER"), "1");
        assert_eq!(tag("TRACKTOTAL"), "4");
        let wi = crate::wav::read_info(&root.join(format!("Digital/{}.wav", names[1]))).unwrap();
        assert_eq!(wi.meta.title, "Blood for the Countess");
        assert_eq!(wi.meta.track, "2/4");
        if p.deliver.mp3
            && std::process::Command::new("ffprobe")
                .arg("-version")
                .output()
                .is_ok()
        {
            let t = ffprobe(&root.join(format!("Digital/{}.mp3", names[0])));
            assert!(t.contains("The Hill of Čachtice"), "{t}");
            assert!(t.contains("Čachtice"), "{t}");
        }
        // CD: four tracks, the songs on the markers' CD frames.
        let cue = std::fs::read_to_string(root.join("CD/disc.cue")).unwrap();
        let starts = cue_starts(&cue);
        assert_eq!(starts.len(), 4, "{cue}");
        assert_eq!(starts[0], 150);
        assert_eq!(
            starts[1] - starts[0],
            (a as f64 * 75.0).round() as u32,
            "{cue}"
        );
        assert_eq!(
            starts[3] - starts[2],
            (b as f64 * 75.0).round() as u32,
            "{cue}"
        );
        assert!(cue.contains("TITLE \"Blood for the Countess\""), "{cue}");
        let wcue = std::fs::read_to_string(w.folder.join("CD/disc.cue")).unwrap();
        let wst = cue_starts(&wcue);
        assert_eq!((wst[0], wst[1]), (starts[0], starts[2]), "{wcue}");
        // Vinyl and tape: a side per file, whole, the songs listed.
        for kind in ["Vinyl", "Tape"] {
            assert!(root.join(format!("{kind}/Side A.wav")).exists());
            assert!(root.join(format!("{kind}/Side B.wav")).exists());
            assert!(!root.join(format!("{kind}/Side C.wav")).exists());
            for side in ["A", "B"] {
                let s = dec(&root.join(format!("{kind}/Side {side}.wav")));
                let ws = dec(&w.folder.join(format!("{kind}/Side {side}.wav")));
                assert_eq!(s[0].len(), ws[0].len(), "{kind} side {side} is not whole");
            }
            let sheet =
                std::fs::read_to_string(root.join(format!("{kind}/Timing sheet.txt"))).unwrap();
            let a_part = &sheet[sheet.find("SIDE A").unwrap()..sheet.find("SIDE B").unwrap()];
            assert!(a_part.contains(" 1. The Hill of Čachtice"), "{sheet}");
            assert!(a_part.contains(" 2. Blood for the Countess"), "{sheet}");
            assert!(
                a_part.contains(&format!("starts  0:{:02}", a.round() as u32)),
                "{sheet}"
            );
            let b_part = &sheet[sheet.find("SIDE B").unwrap()..];
            assert!(b_part.contains(" 4. The Black Mist"), "{sheet}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

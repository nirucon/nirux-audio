//! Export: the full mix, a region or stems (with tails), WAV 24-bit or
//! 32-bit float, FLAC 24-bit, optional loudness normalize
//! (docs/NIRUDAW-DESIGN.md, 10). (Owner: the offline work.)
//!
//! Every render is offline, with a fresh engine and fresh plugin
//! instances made from the project's states (`engine::host::pair`), so
//! the live engine keeps playing. The project is rendered as a copy with
//! the loop, punch, click, count-in and record arming off.
//!
//! * **Mix**: the master, `spec.range` (beats) or the whole project (from
//!   0 to the last clip or part end).
//! * **Region**: `spec.range`, or the loop range (whether the loop is on
//!   or not).
//! * **Stems**: one file per track and per bus, in a dated folder. A
//!   track's stem is the track soloed in place: its own sound plus what
//!   its sends and output busses make of it (reverb and delay tails
//!   included), so the track stems add up to the mix before the master.
//!   A bus stem is the bus's whole output (everything that plays into it,
//!   through its effects; `Program::only`). Stems are taken before the
//!   master: no master effects, master fader or limiter. Muted tracks are
//!   left out. Stems therefore overlap with bus stems (a track's reverb is
//!   in its own stem and in the reverb bus's stem); use the track stems
//!   or the bus stems, not both, to rebuild a mix.
//! * **Tail** (`spec.tail`): after the end the render goes on until the
//!   output has stayed under -90 dBFS for one second (at most 30 s), and
//!   the file ends at the last sample above -90 dBFS.
//! * **Formats**: WAV 24-bit with TPDF dither (+-1 LSB triangular, a fixed
//!   seed, so exports are repeatable), WAV 32-bit float, FLAC 24-bit
//!   (nirumasterlab-core's encoder, TPDF dithered the same way).
//! * **Normalize** (`spec.normalize`, LUFS): one gain so the integrated
//!   loudness (BS.1770, `engine::dsp::integrated`) meets the target, but
//!   never so much that the 4x true peak goes above -1 dBTP: then the gain
//!   is lowered and the result stays under the target ([`Normalized`]
//!   tells). For stems the gain is computed on the mix of the same range
//!   and applied to every stem alike (so their balance stays); the peak
//!   limit then holds for the mix and for each stem.
//!
//! * **MP3** (for listening and sharing; masters stay WAV or FLAC): 320
//!   kbps CBR or V0, through the system's libmp3lame loaded at run time
//!   (`crate::mp3`; nothing is linked or shipped). Without the library the
//!   option is greyed out. The ID3 tag carries the project name as the
//!   title (stems: "PROJECT: STEM") and the artist from settings.json.
use crate::engine::dsp::{integrated, TruePeak};
use crate::engine::host::pair;
use crate::engine::program::BLOCK;
use crate::engine::rt::Cmd;
use crate::ipc::{
    Bundle, ExportFormat, ExportSpec, ExportWhat, FileCheck, ReleaseCheck, TrackJob, TrackRange,
    TrackSound,
};
use crate::model::{clip_end, Monitor, Project, Target, TrackKind};
use crate::tempo::TempoMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The level the tail must stay under (dBFS), as a gain.
pub const TAIL_FLOOR: f32 = 3.162_277_7e-5;
/// The longest tail (seconds).
pub const TAIL_MAX_SECS: f64 = 30.0;
/// The true peak normalize never goes above (dBTP).
pub const NORMALIZE_PEAK_DB: f32 = -1.0;

/// What normalize did.
#[derive(Clone, Debug, PartialEq)]
pub struct Normalized {
    /// The target (LUFS).
    pub target: f32,
    /// Integrated loudness before (LUFS; of the mix for stems).
    pub before: f32,
    /// The gain applied (dB).
    pub gain_db: f32,
    /// Integrated loudness after (LUFS).
    pub after: f32,
    /// The highest true peak after (dBTP; over every file written).
    pub true_peak: f32,
    /// The gain was lowered to keep the true peak at -1 dBTP (the result
    /// is quieter than the target).
    pub peak_limited: bool,
}

/// What an export wrote.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub files: Vec<PathBuf>,
    pub normalized: Option<Normalized>,
    /// The length of the (first) file in seconds, tail included.
    pub seconds: f64,
    /// Rendered on one thread because of this plugin (its name), which
    /// loads in the background (1.5.0).
    pub one_thread: Option<&'static str>,
    /// 1.11.0 export: RELEASE CHECK of the files (the mix, songs, parts
    /// and bundles; None for stems and tracks).
    pub check: Option<ReleaseCheck>,
}

impl Report {
    /// One line for the status bar.
    pub fn message(&self) -> String {
        let what = match self.files.len() {
            1 => self.files[0]
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            n => format!("{n} files"),
        };
        let line = match &self.normalized {
            Some(n) if n.peak_limited => format!(
                "Exported {what}: {:.1} LUFS (target {:.1}, held back by the -1 dBTP peak limit)",
                n.after, n.target
            ),
            Some(n) => format!(
                "Exported {what}: {:.1} LUFS, {:.1} dBTP",
                n.after, n.true_peak
            ),
            None => format!("Exported {what}"),
        };
        let line = match self.one_thread {
            Some(name) => format!("{line} (one thread: {name} loads in the background)"),
            None => line,
        };
        // 1.11.0 export: the release check's warnings, counted.
        let warn = self.check.as_ref().map_or(0, |c| {
            c.warnings.len() + c.files.iter().map(|f| f.warnings.len()).sum::<usize>()
        });
        match warn {
            0 => line,
            1 => format!("{line}; RELEASE CHECK: 1 warning (Ctrl+E)"),
            n => format!("{line}; RELEASE CHECK: {n} warnings (Ctrl+E)"),
        }
    }
}

/// Render and write what `spec` asks for; `progress` gets 0..1. Returns
/// the files written. Runs on a worker thread with its own plugin
/// instances (`engine::host::pair`).
pub fn export(
    p: &Project,
    dir: &Path,
    spec: &ExportSpec,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<PathBuf>, String> {
    export_report(p, dir, spec, progress).map(|r| r.files)
}

/// `export` with what normalize did (for the status line).
pub fn export_report(
    p: &Project,
    dir: &Path,
    spec: &ExportSpec,
    progress: &mut dyn FnMut(f32),
) -> Result<Report, String> {
    export_report_only(p, dir, spec, None, progress)
}

/// `export_report`; stems only of the tracks in `only` when given.
pub fn export_report_only(
    p: &Project,
    dir: &Path,
    spec: &ExportSpec,
    only: Option<&[u32]>,
    progress: &mut dyn FnMut(f32),
) -> Result<Report, String> {
    run(p, dir, spec, only, false, progress)
}

// 1.11.0 export
/// RELEASE CHECK before export: render what `spec` would write, level it
/// as the export would, and measure it; nothing is written.
pub fn check_only(
    p: &Project,
    dir: &Path,
    spec: &ExportSpec,
    progress: &mut dyn FnMut(f32),
) -> Result<ReleaseCheck, String> {
    if spec.what == ExportWhat::Stems {
        return Err("RELEASE CHECK is for the mix, songs and parts (not stems)".into());
    }
    run(p, dir, spec, None, true, progress).map(|r| r.check.unwrap_or_default())
}

/// The export, or (`dry`) only its release check.
fn run(
    p: &Project,
    dir: &Path,
    spec: &ExportSpec,
    only: Option<&[u32]>,
    dry: bool,
    progress: &mut dyn FnMut(f32),
) -> Result<Report, String> {
    // 1.17 mix: every mix version asked for, one after the other.
    if !spec.versions.is_empty() {
        return versions(p, dir, spec, only, dry, progress);
    }
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let pieces = pieces(p, spec, &tm)?;
    let outs = outs(spec);
    if outs.iter().any(|o| o.format.is_mp3()) && !crate::mp3::available() {
        return Err(crate::mp3::MISSING_HINT.into());
    }
    if spec.bundle.is_some() && spec.what == ExportWhat::Stems {
        return Err("Bundles are for the mix, songs and parts: choose MIX".into());
    }
    let out = spec.dir.clone().unwrap_or_else(|| dir.join("export"));
    let mut report = Report {
        one_thread: one_thread_note(p),
        ..Report::default()
    };
    if spec.what == ExportWhat::Stems {
        stems(
            p,
            dir,
            spec,
            only,
            &tm,
            &pieces,
            &out,
            &mut report,
            progress,
        )?;
    } else {
        mixes(
            p,
            dir,
            spec,
            &tm,
            &pieces,
            &outs,
            &out,
            dry,
            &mut report,
            progress,
        )?;
    }
    progress(1.0);
    Ok(report)
}

// 1.17 mix
/// MIX VERSIONS: the export once per stored version (`spec.versions`),
/// each with that version's mixer and named after it ("Song - B LOUDER
/// VOCALS"); the reports joined.
fn versions(
    p: &Project,
    dir: &Path,
    spec: &ExportSpec,
    only: Option<&[u32]>,
    dry: bool,
    progress: &mut dyn FnMut(f32),
) -> Result<Report, String> {
    let m = crate::mixversions::of(p);
    let n = spec.versions.len();
    let mut all = Report::default();
    let mut check: Option<ReleaseCheck> = None;
    for (k, slot) in spec.versions.iter().enumerate() {
        let v = m.version(*slot).ok_or_else(|| {
            format!(
                "MIX {} is empty: store a mix there first",
                crate::mixversions::letter(*slot)
            )
        })?;
        let mut q = crate::mixversions::with_version(p, v)?;
        q.name = v.file_stem(&p.name);
        let one = ExportSpec {
            versions: Vec::new(),
            ..spec.clone()
        };
        let base = k as f32 / n as f32;
        let mut sub = |f: f32| progress((base + f / n as f32).min(0.999));
        let r = run(&q, dir, &one, only, dry, &mut sub)?;
        if k == 0 {
            all.seconds = r.seconds;
            all.normalized = r.normalized;
            all.one_thread = r.one_thread;
        }
        all.files.extend(r.files);
        if let Some(c) = r.check {
            match check.as_mut() {
                None => check = Some(c),
                Some(acc) => {
                    acc.files.extend(c.files);
                    acc.warnings.extend(c.warnings);
                    acc.paths.extend(c.paths);
                }
            }
        }
    }
    all.check = check;
    progress(1.0);
    Ok(all)
}

/// How a piece is rendered apart from what comes after it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Iso {
    /// The project as it is (the whole project).
    Whole,
    /// A song: clips that start at or after its end are left out
    /// (`songs::alone`), so its tail is its own ring-out.
    Song,
    /// A range in the middle (selection, loop, part) with a tail: also
    /// the clips that play on over its end stop there (`cut_after`).
    Cut,
}

/// One file's worth of the project (a song, a part, the range).
#[derive(Clone, Debug)]
struct Piece {
    /// The file name without the extension.
    name: String,
    /// The MP3 title.
    title: String,
    /// The MP3 track number ("2/9"), empty for none.
    track: String,
    a: f64,
    b: f64,
    iso: Iso,
    /// Silence after it (`spec.gap`; songs but the last).
    gap: bool,
}

/// The pieces of an export and the folder kind (None: one file straight
/// in the export folder, as before 1.11.0).
struct Pieces {
    list: Vec<Piece>,
    folder: Option<&'static str>,
}

/// What `spec` covers (docs/NIRUDAW.md, Export: RANGE).
fn pieces(p: &Project, spec: &ExportSpec, tm: &TempoMap) -> Result<Pieces, String> {
    let tail = spec.tail;
    let bundle = spec.bundle.is_some();
    if spec.what == ExportWhat::Album || !spec.songs.is_empty() {
        let all = crate::songs::album(p);
        if all.is_empty() {
            return Err(
                "Nothing to export: the project has no songs (the SONGS row in Record)".into(),
            );
        }
        let n = all.len();
        let chosen: Vec<_> = all
            .into_iter()
            .enumerate()
            .filter(|(i, _)| spec.songs.is_empty() || spec.songs.contains(i))
            .collect();
        if chosen.is_empty() {
            return Err("Nothing to export: no such songs".into());
        }
        let last = chosen.len() - 1;
        let list = chosen
            .into_iter()
            .enumerate()
            .map(|(k, (i, (num, stem, a, b)))| Piece {
                name: stem,
                title: p.songs[i].name.clone(),
                track: format!("{num}/{n}"),
                a,
                b,
                iso: Iso::Song,
                gap: k < last,
            })
            .collect();
        return Ok(Pieces {
            list,
            folder: Some("album"),
        });
    }
    if !spec.parts.is_empty() {
        let mut list = Vec::new();
        for (i, part) in p.parts.iter().enumerate() {
            if !spec.parts.contains(&i) {
                continue;
            }
            let name = safe_name(&part.name).replace('_', " ");
            list.push(Piece {
                name: format!("{:02} {name}", i + 1),
                title: part.name.clone(),
                track: String::new(),
                a: part.start,
                b: part.end,
                iso: if tail { Iso::Cut } else { Iso::Whole },
                gap: false,
            });
        }
        if list.is_empty() {
            return Err("Nothing to export: no such parts".into());
        }
        return Ok(Pieces {
            list,
            folder: Some("parts"),
        });
    }
    let (a, b) = match (spec.what, spec.range) {
        (_, Some(r)) => r,
        (ExportWhat::Region, None) => (p.looping.start, p.looping.end),
        _ => (0.0, p.end_beat(tm)),
    };
    let (a, b) = (a.min(b).max(0.0), a.max(b).max(0.0));
    let from = tm.beat_to_sample(a).round() as i64;
    let frames = (tm.beat_to_sample(b).round() as i64 - from).max(0) as usize;
    if frames == 0 && !tail {
        return Err("Nothing to export: the range is empty".into());
    }
    let ranged = spec.range.is_some() || spec.what == ExportWhat::Region;
    let kind = if spec.what == ExportWhat::Region {
        "-region"
    } else {
        ""
    };
    let name = if bundle {
        file_title(&p.name)
    } else {
        format!("{}{kind}-{}", safe_name(&p.name), stamp())
    };
    Ok(Pieces {
        list: vec![Piece {
            name,
            title: p.name.clone(),
            track: String::new(),
            a,
            b,
            iso: if ranged && tail { Iso::Cut } else { Iso::Whole },
            gap: false,
        }],
        folder: None,
    })
}

/// One kind of file an export writes (a bundle writes several).
#[derive(Clone, Debug, PartialEq)]
struct OutKind {
    /// A folder of its own inside the export's folder (BANDCAMP: "WAV",
    /// "MP3").
    sub: Option<&'static str>,
    format: ExportFormat,
    /// The sample rate (None: the project's).
    rate: Option<u32>,
}

/// The loudness an export is brought to.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Loud {
    target: Option<f32>,
    level: bool,
    ceiling: f32,
    gap: f32,
    shaped: bool,
}

/// The files `spec` writes per piece (the bundle's, or its format).
fn outs(spec: &ExportSpec) -> Vec<OutKind> {
    let one = |format, rate| OutKind {
        sub: None,
        format,
        rate,
    };
    match spec.bundle {
        None => vec![one(spec.format, spec.rate)],
        Some(Bundle::Bandcamp) => {
            let flac = matches!(spec.format, ExportFormat::Flac24 | ExportFormat::Flac16);
            vec![
                OutKind {
                    sub: Some(if flac { "FLAC" } else { "WAV" }),
                    format: if flac {
                        ExportFormat::Flac24
                    } else {
                        ExportFormat::Wav24
                    },
                    rate: spec.rate,
                },
                OutKind {
                    sub: Some("MP3"),
                    format: ExportFormat::Mp3Cbr320,
                    rate: spec.rate,
                },
            ]
        }
        Some(Bundle::Streaming) | Some(Bundle::Cd) => vec![one(ExportFormat::Wav16, Some(44100))],
        Some(Bundle::Demo) => vec![one(ExportFormat::Mp3Cbr320, spec.rate)],
    }
}

/// The loudness of `spec` (STREAMING: -14 LUFS, -1 dBTP, leveled; CD:
/// a 2 s gap when none is set).
fn loud(spec: &ExportSpec) -> Loud {
    let mut l = Loud {
        target: spec.normalize,
        level: spec.level,
        ceiling: spec.ceiling.unwrap_or(NORMALIZE_PEAK_DB).clamp(-12.0, 0.0),
        gap: spec.gap.clamp(0.0, 30.0),
        shaped: spec.shaped,
    };
    match spec.bundle {
        Some(Bundle::Streaming) => {
            l.target = Some(STREAMING_LUFS);
            l.level = true;
            l.ceiling = NORMALIZE_PEAK_DB;
        }
        Some(Bundle::Cd) if l.gap == 0.0 => l.gap = 2.0,
        _ => {}
    }
    l
}

/// The tail of `spec`.
fn tail_of(spec: &ExportSpec) -> Tail {
    match (spec.tail, spec.tail_secs) {
        (false, _) => Tail::Off,
        (true, None) => Tail::Auto,
        (true, Some(s)) => Tail::Secs(s.clamp(0.0, TAIL_MAX_SECS as f32) as f64),
    }
}

/// The project piece `pc` renders from (clips after it left out).
fn piece_copy(p: &Project, pc: &Piece, tm: &TempoMap) -> Project {
    match pc.iso {
        Iso::Whole => offline_copy(p),
        Iso::Song => offline_copy(&crate::songs::alone(p, pc.b)),
        Iso::Cut => offline_copy(&cut_after(p, pc.b, tm)),
    }
}

/// The samples (from, frames) of beats `a..b`.
fn span(tm: &TempoMap, a: f64, b: f64) -> (i64, usize) {
    let from = tm.beat_to_sample(a).round() as i64;
    let frames = (tm.beat_to_sample(b).round() as i64 - from).max(0) as usize;
    (from, frames)
}

/// MIX, a range, songs, parts or a bundle: one file per piece and kind.
#[allow(clippy::too_many_arguments)]
fn mixes(
    p: &Project,
    dir: &Path,
    spec: &ExportSpec,
    tm: &TempoMap,
    pieces: &Pieces,
    outs: &[OutKind],
    out: &Path,
    dry: bool,
    report: &mut Report,
    progress: &mut dyn FnMut(f32),
) -> Result<(), String> {
    let lo = loud(spec);
    let tail = tail_of(spec);
    let base = safe_name(&p.name);
    let folder = match (spec.bundle, pieces.folder) {
        (Some(b), _) => out.join(format!(
            "{base}-{}-{}",
            b.name().to_ascii_lowercase(),
            stamp()
        )),
        (None, Some(kind)) => out.join(format!("{base}-{kind}-{}", stamp())),
        (None, None) => out.to_path_buf(),
    };
    let artist = spec.artist.clone().unwrap_or_default();
    let n = pieces.list.len();
    let rate = p.sample_rate;
    // AS MIXED with LEVEL SONGS: the songs meet at their average
    // loudness, so every song is measured first.
    let mut target = lo.target;
    let mut spill: Vec<PathBuf> = Vec::new();
    let share = if lo.level && lo.target.is_none() && n > 1 {
        0.5
    } else {
        0.0
    };
    if share > 0.0 {
        let mut energy = Vec::new();
        for (k, pc) in pieces.list.iter().enumerate() {
            let (from, frames) = span(tm, pc.a, pc.b);
            let copy = piece_copy(p, pc, tm);
            let (l, r) = render(&copy, dir, None, from, frames, tail, &mut |f| {
                progress((k as f32 + f) / n as f32 * share * 0.97)
            });
            let lufs = loudness(&l, &r, rate);
            if lufs > -70.0 {
                energy.push(lufs);
            }
            let tmp = std::env::temp_dir().join(format!(
                "nirudaw-export-{}-{k}-{}.f32",
                std::process::id(),
                stamp()
            ));
            spill_write(&tmp, &l, &r)?;
            spill.push(tmp);
        }
        target = Some(mean_lufs(&energy));
    }
    let done_spill = |spill: &[PathBuf]| {
        for f in spill {
            let _ = std::fs::remove_file(f);
        }
    };
    let mut checks = Vec::new();
    let mut paths = Vec::new();
    let mut peak = f32::MIN;
    let mut first_norm: Option<Normalized> = None;
    if !dry {
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let result = (|| -> Result<(), String> {
        for (k, pc) in pieces.list.iter().enumerate() {
            let at = |f: f32| share + (k as f32 + f) / n as f32 * (1.0 - share);
            let (l0, r0) = match spill.get(k) {
                Some(f) => spill_read(f)?,
                None => {
                    let (from, frames) = span(tm, pc.a, pc.b);
                    let copy = piece_copy(p, pc, tm);
                    render(&copy, dir, None, from, frames, tail, &mut |f| {
                        progress(at(f * 0.9) * 0.97)
                    })
                }
            };
            // Each rate once: converted, brought to the loudness, written
            // in every kind at that rate.
            let mut rates: Vec<u32> = Vec::new();
            for o in outs {
                let r = o.rate.unwrap_or(rate);
                if !rates.contains(&r) {
                    rates.push(r);
                }
            }
            for (ri, &orate) in rates.iter().enumerate() {
                let (mut l, mut r) = if orate == rate {
                    (l0.clone(), r0.clone())
                } else {
                    nirumasterlab_core::src::convert_stereo(&l0, &r0, rate, orate)
                };
                let mut limited = 0.0;
                if let Some(t) = target {
                    if lo.level {
                        let (g, lim) = level(&mut l, &mut r, orate, t, lo.ceiling);
                        limited = lim;
                        let res = Normalized {
                            target: t,
                            before: loudness(&l0, &r0, rate),
                            gain_db: g,
                            after: loudness(&l, &r, orate),
                            true_peak: true_peak_db(&l, &r),
                            peak_limited: false,
                        };
                        peak = peak.max(res.true_peak);
                        first_norm.get_or_insert(res);
                    } else {
                        let (g, nn) = normalize_gain(&l, &r, orate, t, lo.ceiling);
                        apply_gain(&mut l, &mut r, g);
                        let res = finish_norm(nn, g, &[(&l, &r)], orate);
                        peak = peak.max(res.true_peak);
                        first_norm.get_or_insert(res);
                    }
                } else if lo.level {
                    // One piece AS MIXED: its own loudness, the peaks held.
                    let t = loudness(&l, &r, orate);
                    if t > -70.0 && true_peak_db(&l, &r) > lo.ceiling {
                        limited = level(&mut l, &mut r, orate, t, lo.ceiling).1;
                    }
                }
                if pc.gap && lo.gap > 0.0 {
                    let g = (lo.gap as f64 * orate as f64) as usize;
                    l.resize(l.len() + g, 0.0);
                    r.resize(r.len() + g, 0.0);
                }
                let ext_of = |o: &OutKind| o.format.ext();
                let first = outs
                    .iter()
                    .find(|o| o.rate.unwrap_or(rate) == orate)
                    .map(|o| format!("{}.{}", pc.name, ext_of(o)))
                    .unwrap_or_default();
                if ri == 0 {
                    checks.push(file_check(&first, &l, &r, orate, limited));
                }
                if dry {
                    continue;
                }
                for o in outs.iter().filter(|o| o.rate.unwrap_or(rate) == orate) {
                    let into = match o.sub {
                        Some(s) => folder.join(s),
                        None => folder.clone(),
                    };
                    std::fs::create_dir_all(&into)
                        .map_err(|e| format!("{}: {e}", into.display()))?;
                    let path = into.join(format!("{}.{}", pc.name, ext_of(o)));
                    let tags = crate::mp3::Tags {
                        title: pc.title.clone(),
                        artist: artist.clone(),
                        album: if pc.track.is_empty() {
                            String::new()
                        } else {
                            p.name.clone()
                        },
                        track: pc.track.clone(),
                    };
                    write_as(&path, o.format, orate, lo.shaped, &l, &r, &tags)?;
                    if report.files.is_empty() {
                        report.seconds = l.len() as f64 / orate as f64;
                    }
                    paths.push(path.clone());
                    report.files.push(path);
                }
            }
            progress(at(1.0) * 0.97);
        }
        Ok(())
    })();
    done_spill(&spill);
    result?;
    if let Some(mut nn) = first_norm {
        nn.true_peak = peak;
        report.normalized = Some(nn);
    }
    let warnings = group_warnings(&checks, lo.level);
    report.check = Some(ReleaseCheck {
        files: checks,
        warnings,
        written: !dry,
        paths,
    });
    Ok(())
}

/// STEMS: one file per track and bus for each piece (songs and parts:
/// a folder per piece inside the stems folder).
#[allow(clippy::too_many_arguments)]
fn stems(
    p: &Project,
    dir: &Path,
    spec: &ExportSpec,
    only: Option<&[u32]>,
    tm: &TempoMap,
    pieces: &Pieces,
    out: &Path,
    report: &mut Report,
    progress: &mut dyn FnMut(f32),
) -> Result<(), String> {
    let tail = tail_of(spec);
    let base = safe_name(&p.name);
    let stem_dir = out.join(format!("{base}-stems-{}", stamp()));
    let mut list = stem_list(p);
    if let Some(o) = only {
        list.retain(|(id, _)| o.contains(id));
    }
    if list.is_empty() {
        return Err("Nothing to export: no tracks".into());
    }
    let ceiling = spec.ceiling.unwrap_or(NORMALIZE_PEAK_DB).clamp(-12.0, 0.0);
    let orate = spec.rate.unwrap_or(p.sample_rate);
    let ext = spec.format.ext();
    let artist = spec.artist.clone().unwrap_or_default();
    let np = pieces.list.len();
    for (pi, pc) in pieces.list.iter().enumerate() {
        let (from, frames) = span(tm, pc.a, pc.b);
        let src = match pc.iso {
            Iso::Whole => p.clone(),
            Iso::Song => crate::songs::alone(p, pc.b),
            Iso::Cut => cut_after(p, pc.b, tm),
        };
        let into = if pieces.folder.is_some() {
            stem_dir.join(&pc.name)
        } else {
            stem_dir.clone()
        };
        let total = list.len() + usize::from(spec.normalize.is_some());
        let at = |f: f32| (pi as f32 + f) / np as f32 * 0.95;
        let mut gain = 1.0f32;
        let mut norm = None;
        let conv = |l: Vec<f32>, r: Vec<f32>| {
            if orate == p.sample_rate {
                (l, r)
            } else {
                nirumasterlab_core::src::convert_stereo(&l, &r, p.sample_rate, orate)
            }
        };
        if let Some(target) = spec.normalize {
            let (l, r) = render(
                &offline_copy(&src),
                dir,
                None,
                from,
                frames,
                tail,
                &mut |f| progress(at(f / total as f32)),
            );
            let (l, r) = conv(l, r);
            let (g, n) = normalize_gain(&l, &r, orate, target, ceiling);
            gain = g;
            norm = Some((n, l, r));
        }
        let mut rendered: Vec<(String, String, Vec<f32>, Vec<f32>)> = Vec::new();
        for (k, (id, name)) in list.iter().enumerate() {
            let done = k + usize::from(spec.normalize.is_some());
            let (copy, only) = stem_copy(&src, *id);
            let (l, r) = render(&copy, dir, only, from, frames, tail, &mut |f| {
                progress(at((done as f32 + f) / total as f32))
            });
            let (l, r) = conv(l, r);
            rendered.push((
                format!("{:02}-{}.{ext}", k + 1, safe_name(name)),
                name.clone(),
                l,
                r,
            ));
        }
        if let Some((n, mut ml, mut mr)) = norm {
            // The peak limit holds for the mix and for every stem.
            let mut peak = true_peak_db(&ml, &mr);
            for (_, _, l, r) in &rendered {
                peak = peak.max(true_peak_db(l, r));
            }
            let mut g = gain;
            let room = db_to_lin(ceiling - peak);
            if g > room {
                g = room;
            }
            for (_, _, l, r) in rendered.iter_mut() {
                apply_gain(l, r, g);
            }
            apply_gain(&mut ml, &mut mr, g);
            let mut all: Vec<(&[f32], &[f32])> = vec![(&ml, &mr)];
            all.extend(
                rendered
                    .iter()
                    .map(|(_, _, l, r)| (l.as_slice(), r.as_slice())),
            );
            let mut res = finish_norm(n, g, &all, orate);
            res.after = loudness(&ml, &mr, orate);
            if report.normalized.is_none() {
                report.normalized = Some(res);
            }
        }
        std::fs::create_dir_all(&into).map_err(|e| format!("{}: {e}", into.display()))?;
        for (name, stem, l, r) in &rendered {
            let path = into.join(name);
            let t = crate::mp3::Tags {
                title: format!("{}: {stem}", p.name),
                artist: artist.clone(),
                ..Default::default()
            };
            write_as(&path, spec.format, orate, spec.shaped, l, r, &t)?;
            if report.files.is_empty() {
                report.seconds = l.len() as f64 / orate as f64;
            }
            report.files.push(path);
        }
    }
    Ok(())
}

/// Render track `id` alone for a render in place or a freeze: its clips
/// through its plugins, before its fader, pan, sends and output (those
/// stay with the track that plays the render), from the start of the
/// project to its end with the tail. Written as a 32-bit float WAV in the
/// project's media folder at `p.sample_rate`; returns the file (relative
/// to the project) and its frames.
pub fn render_track(
    p: &Project,
    dir: &Path,
    id: u32,
    progress: &mut dyn FnMut(f32),
) -> Result<(String, u64), String> {
    let t = p.track(id).ok_or("no such track")?.clone();
    let mut q = offline_copy(p);
    q.master.fx.clear();
    q.master.volume_db = 0.0;
    q.master.automation.clear();
    q.master.limiter = false;
    for x in q.tracks.iter_mut() {
        let me = x.id == id;
        let x = Arc::make_mut(x);
        x.solo = me;
        if me {
            x.mute = false;
            x.volume_db = 0.0;
            x.pan = 0.0;
            x.sends.clear();
            x.output = None;
            x.automation
                .retain(|l| !matches!(l.target, Target::Volume | Target::Pan | Target::Send(_)));
        }
    }
    let tm = TempoMap::new(&q.time, q.sample_rate);
    let end = t
        .clips
        .iter()
        .filter(|c| !c.mute)
        .map(|c| clip_end(c, &tm))
        .fold(0.0f64, f64::max);
    let frames = tm.beat_to_sample(end).round().max(0.0) as usize;
    if frames == 0 {
        return Err("nothing to render".into());
    }
    let (l, r) = render(&q, dir, None, 0, frames, Tail::Auto, progress);
    let media = dir.join("media");
    std::fs::create_dir_all(&media).map_err(|e| format!("{}: {e}", media.display()))?;
    let base = format!("render-{}-{}", safe_name(&t.name), stamp());
    let mut name = format!("{base}.wav");
    let mut k = 2;
    while media.join(&name).exists() {
        name = format!("{base}-{k}.wav");
        k += 1;
    }
    write_file(
        &media.join(&name),
        ExportFormat::Wav32f,
        q.sample_rate,
        &l,
        &r,
        &crate::mp3::Tags::default(),
    )?;
    Ok((format!("media/{name}"), l.len() as u64))
}

/// A file name that keeps the words as they are ("NIRUX TEST - SNARE"):
/// letters, digits, spaces, `-`, `_`, `.`, `(`, `)`, `&` and `+` kept,
/// everything else becomes a space (runs collapsed), at most 80
/// characters, never empty.
pub fn file_title(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = if c.is_alphanumeric() || " -_.()&+".contains(c) {
            c
        } else {
            ' '
        };
        if c == ' ' && (out.ends_with(' ') || out.is_empty()) {
            continue;
        }
        out.push(c);
        if out.chars().count() >= 80 {
            break;
        }
    }
    let t = out.trim().trim_start_matches('.').trim().to_string();
    if t.is_empty() {
        "untitled".into()
    } else {
        t
    }
}

/// `dir/name.ext`, or `dir/name 2.ext` (3, ...) when that is taken.
fn free_path(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{name}.{ext}"));
    let mut k = 2;
    while p.exists() {
        p = dir.join(format!("{name} {k}.{ext}"));
        k += 1;
    }
    p
}

/// The beats (start, end) a track export covers. `at`: the play
/// position (for the part it is in).
pub fn track_range(p: &Project, job: &TrackJob, at: f64) -> Result<(f64, f64), String> {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let r = match job.range {
        TrackRange::Song => (0.0, p.end_beat(&tm)),
        TrackRange::Loop => (p.looping.start, p.looping.end),
        TrackRange::Part => {
            let part = p
                .parts
                .iter()
                .find(|q| q.start <= at && q.end > at)
                .or(p.parts.first())
                .ok_or("no parts in this project (choose SONG or LOOP)")?;
            (part.start, part.end)
        }
        TrackRange::Clips => {
            let mut s = f64::MAX;
            let mut e = f64::MIN;
            for t in &p.tracks {
                for c in t.clips.iter().filter(|c| job.clips.contains(&c.id)) {
                    s = s.min(c.start);
                    e = e.max(clip_end(c, &tm));
                }
            }
            if e <= s {
                return Err("no such clips".into());
            }
            (s, e)
        }
    };
    if r.1 - r.0 < 1e-6 {
        return Err("Nothing to export: the range is empty".into());
    }
    Ok(r)
}

/// The project as track `id` sounds alone (`sound`), only `clips` of it
/// playing when given.
pub fn track_copy(p: &Project, id: u32, sound: TrackSound, clips: &[u32]) -> Project {
    let mut q = offline_copy(p);
    if sound != TrackSound::Master {
        q.master.fx.clear();
        q.master.volume_db = 0.0;
        q.master.automation.clear();
        q.master.limiter = false;
    }
    for x in q.tracks.iter_mut() {
        let me = x.id == id;
        if !me && !x.solo {
            continue;
        }
        let x = Arc::make_mut(x);
        x.solo = me;
        if !me {
            continue;
        }
        x.mute = false;
        if !clips.is_empty() {
            for c in x.clips.iter_mut() {
                let m = !clips.contains(&c.id);
                if c.mute != m {
                    Arc::make_mut(c).mute = m;
                }
            }
        }
        match sound {
            TrackSound::Master => {}
            TrackSound::Fx | TrackSound::Dry => {
                x.sends.clear();
                x.output = None;
                x.automation
                    .retain(|l| !matches!(l.target, Target::Send(_)));
                if sound == TrackSound::Dry {
                    let inst = x.instrument.as_ref().map(|i| i.id);
                    x.fx.clear();
                    x.volume_db = 0.0;
                    x.pan = 0.0;
                    x.automation
                        .retain(|l| matches!(&l.target, Target::Param(s, _) if Some(*s) == inst));
                }
            }
        }
    }
    q
}

/// EXPORT TRACK / EXPORT CLIP: one file per track of `job` named
/// "<Project> - <TRACK>" (a clip: "<Project> - <TRACK> - <CLIP>") in the
/// export folder; the stems of some tracks when `spec.what` is Stems.
/// `at` is the play position (TrackRange::Part).
pub fn export_tracks(
    p: &Project,
    dir: &Path,
    spec: &ExportSpec,
    job: &TrackJob,
    at: f64,
    progress: &mut dyn FnMut(f32),
) -> Result<Report, String> {
    if spec.what == ExportWhat::Stems {
        return export_report_only(p, dir, spec, Some(&job.tracks), progress);
    }
    if job.tracks.is_empty() {
        return Err("no track to export".into());
    }
    if spec.format.is_mp3() && !crate::mp3::available() {
        return Err(crate::mp3::MISSING_HINT.into());
    }
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let (a, b) = match spec.range {
        Some(r) => r,
        None => track_range(p, job, at)?,
    };
    let (a, b) = (a.min(b).max(0.0), a.max(b).max(0.0));
    let from = tm.beat_to_sample(a).round() as i64;
    let frames = (tm.beat_to_sample(b).round() as i64 - from).max(0) as usize;
    let out = spec.dir.clone().unwrap_or_else(|| dir.join("export"));
    let ext = spec.format.ext();
    let orate = spec.rate.unwrap_or(p.sample_rate);
    let mut report = Report {
        one_thread: one_thread_note(p),
        ..Report::default()
    };
    let n = job.tracks.len();
    for (k, id) in job.tracks.iter().enumerate() {
        let t = p.track(*id).ok_or("no such track")?;
        let copy = track_copy(p, *id, job.sound, &job.clips);
        let (mut l, mut r) = render(&copy, dir, None, from, frames, tail_of(spec), &mut |f| {
            progress((k as f32 + f) / n as f32 * 0.95)
        });
        if orate != p.sample_rate {
            (l, r) = nirumasterlab_core::src::convert_stereo(&l, &r, p.sample_rate, orate);
        }
        if let Some(target) = spec.normalize {
            let ceiling = spec.ceiling.unwrap_or(NORMALIZE_PEAK_DB).clamp(-12.0, 0.0);
            let (g, nn) = normalize_gain(&l, &r, orate, target, ceiling);
            apply_gain(&mut l, &mut r, g);
            report.normalized = Some(finish_norm(nn, g, &[(&l, &r)], orate));
        }
        let track = if t.name.trim().is_empty() {
            format!("TRACK {}", k + 1)
        } else {
            t.name.clone()
        };
        let mut title = format!("{} - {track}", p.name);
        if !job.clips.is_empty() {
            let clip = t
                .clips
                .iter()
                .find(|c| job.clips.contains(&c.id))
                .map(|c| c.name.clone())
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| "CLIP".into());
            title = format!("{title} - {clip}");
        }
        std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        let path = free_path(&out, &file_title(&title), ext);
        let artist = spec.artist.clone().unwrap_or_default();
        write_as(
            &path,
            spec.format,
            orate,
            spec.shaped,
            &l,
            &r,
            &crate::mp3::Tags {
                title,
                artist,
                ..Default::default()
            },
        )?;
        if report.files.is_empty() {
            report.seconds = l.len() as f64 / orate as f64;
        }
        report.files.push(path);
    }
    progress(1.0);
    Ok(report)
}

/// Render track `id` for a render in place: with its plugins (`fx`) or
/// the instrument alone, only `clips` of it when given (from their
/// start), before its fader, pan, sends and output. Returns the file
/// (relative to the project), its frames and the beat it starts at.
pub fn render_track_with(
    p: &Project,
    dir: &Path,
    id: u32,
    fx: bool,
    clips: &[u32],
    progress: &mut dyn FnMut(f32),
) -> Result<(String, u64, f64), String> {
    let t = p.track(id).ok_or("no such track")?.clone();
    let mut q = track_copy(p, id, TrackSound::Dry, clips);
    if fx {
        // The plugins back (track_copy's dry took them away).
        if let Some(x) = q.tracks.iter_mut().find(|x| x.id == id) {
            let x = Arc::make_mut(x);
            x.fx = t.fx.clone();
            x.automation = t
                .automation
                .iter()
                .filter(|l| !matches!(l.target, Target::Volume | Target::Pan | Target::Send(_)))
                .cloned()
                .collect();
        }
    }
    let tm = TempoMap::new(&q.time, q.sample_rate);
    let playing: Vec<&Arc<crate::model::Clip>> = t
        .clips
        .iter()
        .filter(|c| !c.mute || clips.contains(&c.id))
        .filter(|c| clips.is_empty() || clips.contains(&c.id))
        .collect();
    let end = playing
        .iter()
        .map(|c| clip_end(c, &tm))
        .fold(0.0f64, f64::max);
    let start = if clips.is_empty() {
        0.0
    } else {
        playing.iter().map(|c| c.start).fold(f64::MAX, f64::min)
    };
    let from = tm.beat_to_sample(start).round().max(0.0) as i64;
    let frames = (tm.beat_to_sample(end).round() as i64 - from).max(0) as usize;
    if frames == 0 {
        return Err("nothing to render".into());
    }
    let (l, r) = render(&q, dir, None, from, frames, Tail::Auto, progress);
    let media = dir.join("media");
    std::fs::create_dir_all(&media).map_err(|e| format!("{}: {e}", media.display()))?;
    let kind = if fx { "render" } else { "dry" };
    let base = format!("{kind}-{}-{}", safe_name(&t.name), stamp());
    let mut name = format!("{base}.wav");
    let mut k = 2;
    while media.join(&name).exists() {
        name = format!("{base}-{k}.wav");
        k += 1;
    }
    write_file(
        &media.join(&name),
        ExportFormat::Wav32f,
        q.sample_rate,
        &l,
        &r,
        &crate::mp3::Tags::default(),
    )?;
    Ok((format!("media/{name}"), l.len() as u64, start))
}

// 1.16 drums2
/// BAKE TO AUDIO (`drumkit::bake`): track `id` alone as it plays, with
/// FEEL, the notes of the track it plays (ONE MIDI TRACK) or the output of
/// its instrument track (KIT OUTPUTS), before its fader, pan and sends;
/// after its effects when `fx`. From the first clip that plays it to the
/// last, with the tail. Returns the file (relative to the project), its
/// frames and the beat it starts at.
pub fn render_bake(
    p: &Project,
    dir: &Path,
    id: u32,
    fx: bool,
    progress: &mut dyn FnMut(f32),
) -> Result<(String, u64, f64), String> {
    let t = p.track(id).ok_or("no such track")?.clone();
    let mut q = track_copy(p, id, TrackSound::Dry, &[]);
    if let Some(x) = q.tracks.iter_mut().find(|x| x.id == id) {
        let x = Arc::make_mut(x);
        if fx {
            x.fx = t.fx.clone();
            x.automation = t
                .automation
                .iter()
                .filter(|l| !matches!(l.target, Target::Volume | Target::Pan | Target::Send(_)))
                .cloned()
                .collect();
        }
    }
    // The clips that make its sound: its own, and those of the track it
    // plays the notes or the output of (that one never reaches the
    // master here: only this track is soloed).
    let tm = TempoMap::new(&q.time, q.sample_rate);
    let mut from_ids = vec![id];
    from_ids.extend(t.x.midi_from);
    from_ids.extend(t.x.aux_from.map(|a| a.track));
    let mut a = f64::MAX;
    let mut b = 0.0f64;
    for fid in from_ids {
        if let Some(x) = p.track(fid) {
            for c in x.clips.iter().filter(|c| !c.mute) {
                a = a.min(c.start);
                b = b.max(clip_end(c, &tm));
            }
        }
    }
    if b <= 0.0 || a == f64::MAX {
        return Err(format!("{} has nothing to bake", t.name));
    }
    let start = a.max(0.0);
    let from = tm.beat_to_sample(start).round().max(0.0) as i64;
    let frames = (tm.beat_to_sample(b).round() as i64 - from).max(0) as usize;
    if frames == 0 {
        return Err(format!("{} has nothing to bake", t.name));
    }
    let (l, r) = render(&q, dir, None, from, frames, Tail::Auto, progress);
    let media = dir.join("media");
    std::fs::create_dir_all(&media).map_err(|e| format!("{}: {e}", media.display()))?;
    let base = format!("bake-{}-{}", safe_name(&t.name), stamp());
    let mut name = format!("{base}.wav");
    let mut k = 2;
    while media.join(&name).exists() {
        name = format!("{base}-{k}.wav");
        k += 1;
    }
    write_file(
        &media.join(&name),
        ExportFormat::Wav32f,
        q.sample_rate,
        &l,
        &r,
        &crate::mp3::Tags::default(),
    )?;
    Ok((format!("media/{name}"), l.len() as u64, start))
}

/// The tracks that get a stem: (id, name), every unmuted track and bus in
/// the project's order.
fn stem_list(p: &Project) -> Vec<(u32, String)> {
    p.tracks
        .iter()
        .filter(|t| !t.mute && t.kind != TrackKind::Vca)
        .map(|t| (t.id, t.name.clone()))
        .collect()
}

/// The project as an offline render plays it: no loop, punch, click or
/// arming, no input monitoring.
fn offline_copy(p: &Project) -> Project {
    let mut q = p.clone();
    q.looping.on = false;
    q.punch.on = false;
    q.click.on = false;
    q.click.count_in = 0;
    for t in q.tracks.iter_mut() {
        if t.arm || t.monitor != Monitor::Off {
            let t = Arc::make_mut(t);
            t.arm = false;
            t.monitor = Monitor::Off;
        }
    }
    q
}

/// The copy that renders the stem of track `id`, and the `only` track:
/// a track soloed in place, or a bus as the only thing reaching the
/// master. No master effects, fader or limiter.
fn stem_copy(p: &Project, id: u32) -> (Project, Option<u32>) {
    let mut q = offline_copy(p);
    q.master.fx.clear();
    q.master.volume_db = 0.0;
    q.master.automation.clear();
    q.master.limiter = false;
    let bus = q.track(id).is_some_and(|t| t.kind == TrackKind::Bus);
    for t in q.tracks.iter_mut() {
        let solo = !bus && t.id == id;
        if t.solo != solo {
            Arc::make_mut(t).solo = solo;
        }
    }
    (q, bus.then_some(id))
}

/// ASSIST (1.6.0): the mix (`stem` None) or one track's stem from beat
/// `a` to `b`, without the tail, as buffers (nothing is written). The
/// stem keeps the track's fader and pan, without the master.
pub fn render_range(
    p: &Project,
    dir: &Path,
    stem: Option<u32>,
    a: f64,
    b: f64,
) -> (Vec<f32>, Vec<f32>) {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let (a, b) = (a.min(b).max(0.0), a.max(b).max(0.0));
    let from = tm.beat_to_sample(a).round() as i64;
    let frames = (tm.beat_to_sample(b).round() as i64 - from).max(0) as usize;
    if frames == 0 {
        return (Vec::new(), Vec::new());
    }
    let (copy, only) = match stem {
        Some(id) => stem_copy(p, id),
        None => (offline_copy(p), None),
    };
    render(&copy, dir, only, from, frames, Tail::Off, &mut |_| {})
}

/// Render `p` offline from `from` for `frames` (and the tail): (left,
/// right). The limiter's look-ahead is rendered first and dropped, so the
/// output lines up with the timeline. `progress` gets 0..1 of this render.
/// Worker threads for an export (1.5.0): `NIRUDAW_EXPORT_THREADS` (0:
/// this thread alone), else the engine's DSP threads setting
/// (`dsp_threads` 0 in settings.json, or `NIRUDAW_DSP_THREADS=0`, makes
/// exports single-threaded too).
pub fn export_workers() -> usize {
    if let Some(n) = std::env::var("NIRUDAW_EXPORT_THREADS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
    {
        return n.min(crate::engine::pool::MAX_WORKERS);
    }
    crate::devices::Settings::load().dsp_workers()
}

/// The first plugin in `p` that loads in the background
/// (`plugins::LOADS_IN_BACKGROUND`), by its name: exports of `p` run on
/// one thread so they stay the same bit for bit.
pub fn background_plugin(p: &Project) -> Option<&'static str> {
    p.tracks
        .iter()
        .flat_map(|t| t.instrument.iter().chain(t.fx.iter()))
        .chain(p.master.fx.iter())
        .filter(|s| crate::plugins::loads_in_background(&s.plugin))
        .find_map(|s| crate::plugins::find(&s.plugin).map(|e| e.name))
}

/// Worker threads for exporting `p`: none when a plugin in it loads in
/// the background, else `export_workers()`.
pub fn workers_for(p: &Project) -> usize {
    workers_with(p, export_workers())
}

/// `workers` threads for `p`, or none when a plugin in it loads in the
/// background.
fn workers_with(p: &Project, workers: usize) -> usize {
    if background_plugin(p).is_some() {
        0
    } else {
        workers
    }
}

/// Why an export of `p` runs on one thread when it could use workers.
fn one_thread_note(p: &Project) -> Option<&'static str> {
    background_plugin(p).filter(|_| export_workers() > 0)
}

fn render(
    p: &Project,
    dir: &Path,
    only: Option<u32>,
    from: i64,
    frames: usize,
    tail: impl Into<Tail>,
    progress: &mut dyn FnMut(f32),
) -> (Vec<f32>, Vec<f32>) {
    let tail: Tail = tail.into();
    // 1.9.0 hw: through the hardware in real time when a hardware insert
    // plays in this render.
    let live = LIVE.with(|l| l.borrow_mut().take());
    if let Some(mut lr) = live {
        let out = if lr.wants(p) {
            Some(lr.render(p, only, from, frames, tail != Tail::Off, progress))
        } else {
            None
        };
        LIVE.with(|l| *l.borrow_mut() = Some(lr));
        match out {
            Some(Some(mut x)) => {
                // 1.11.0 export: a fixed tail is that long.
                if let Tail::Secs(s) = tail {
                    let n = frames + (s * p.sample_rate as f64).round() as usize;
                    x.0.resize(n, 0.0);
                    x.1.resize(n, 0.0);
                }
                return x;
            }
            Some(None) => std::panic::resume_unwind(Box::new(Cancelled)),
            None => {}
        }
    }
    render_on(p, dir, only, from, frames, tail, progress, workers_for(p))
}

// 1.9.0 hw
/// A render through the live engine in real time (a hardware insert
/// plays): every render of this thread goes through it when it `wants`
/// the project (`set_live`). None from `render`: cancelled.
pub trait LiveRender {
    fn wants(&self, p: &Project) -> bool;
    fn render(
        &mut self,
        p: &Project,
        only: Option<u32>,
        from: i64,
        frames: usize,
        tail: bool,
        progress: &mut dyn FnMut(f32),
    ) -> Option<(Vec<f32>, Vec<f32>)>;
}

thread_local! {
    static LIVE: std::cell::RefCell<Option<Box<dyn LiveRender>>> = const { std::cell::RefCell::new(None) };
}

/// The real-time renderer for this thread's renders (None: offline).
pub fn set_live(r: Option<Box<dyn LiveRender>>) {
    LIVE.with(|l| *l.borrow_mut() = r);
}

/// A real-time render was cancelled (the panic payload `render` unwinds
/// with; `std::panic::resume_unwind` runs no panic hook).
pub struct Cancelled;

/// Whether a caught panic is a cancelled real-time render.
pub fn was_cancelled(e: &(dyn std::any::Any + Send)) -> bool {
    e.is::<Cancelled>()
}

/// `render` with `workers` worker threads processing the tracks (0: this
/// thread alone). The tracks are mixed in track order on this thread
/// whichever thread processed them, so the result is the same bit for
/// bit (`export_threads_render_bit_identical`).
#[allow(clippy::too_many_arguments)]
fn render_on(
    p: &Project,
    dir: &Path,
    only: Option<u32>,
    from: i64,
    frames: usize,
    tail: impl Into<Tail>,
    progress: &mut dyn FnMut(f32),
    workers: usize,
) -> (Vec<f32>, Vec<f32>) {
    let tail: Tail = tail.into();
    let rate = p.sample_rate.max(1);
    // 1.7.0 timing: started again (up to `RENDER_RETRIES` times) when a
    // plugin's latency comes out other than it said when it was made, so
    // it is compensated from the first sample.
    let mut known = std::collections::HashMap::new();
    let mut attempt = 0;
    let (mut l, mut r, lat) = loop {
        let (mut host, mut rt) = pair(rate as f32, None);
        if workers > 0 && p.tracks.len() > 1 {
            rt.set_pool(crate::engine::pool::Pool::new(workers, 0), true);
        }
        rt.offline = true;
        host.only = only;
        host.known_latency = std::mem::take(&mut known);
        host.sync(p, dir);
        host.send(Cmd::Locate(from));
        host.send(Cmd::Play);
        // 1.7.0 timing: the whole mix delay (the plugins' latency as well
        // as the limiter's look-ahead), so the export is on the grid.
        let lat = host.mix_delay.max(rt.latency());
        let max_tail = match tail {
            Tail::Off => 0,
            Tail::Auto => (TAIL_MAX_SECS * rate as f64) as usize,
            // 1.11.0 export: a fixed tail.
            Tail::Secs(s) => (s.clamp(0.0, TAIL_MAX_SECS) * rate as f64).round() as usize,
        };
        let fixed = matches!(tail, Tail::Secs(_));
        let main = frames + lat;
        let mut l: Vec<f32> = Vec::with_capacity(
            main + if tail != Tail::Off {
                (rate as usize * 2).max(max_tail * usize::from(fixed))
            } else {
                0
            },
        );
        let mut r: Vec<f32> = Vec::with_capacity(l.capacity());
        let mut cl = vec![0.0f32; BLOCK];
        let mut cr = vec![0.0f32; BLOCK];
        let mut quiet = 0usize;
        let mut last_report = 0usize;
        let mut again = false;
        loop {
            let at = l.len();
            let n = if at < main {
                BLOCK.min(main - at)
            } else if tail != Tail::Off && at < main + max_tail && (fixed || quiet < rate as usize)
            {
                BLOCK.min(main + max_tail - at)
            } else {
                break;
            };
            l.resize(at + n, 0.0);
            r.resize(at + n, 0.0);
            rt.process(
                &[],
                [&mut l[at..], &mut r[at..], &mut cl[..n], &mut cr[..n]],
            );
            host.collect();
            if host.latency_moved && attempt < crate::engine::host::RENDER_RETRIES {
                again = true;
                break;
            }
            // Quiet counting starts with the tail (after the look-ahead).
            for i in at..at + n {
                if i < main {
                    continue;
                }
                if l[i].abs() < TAIL_FLOOR && r[i].abs() < TAIL_FLOOR {
                    quiet += 1;
                } else {
                    quiet = 0;
                }
            }
            if at + n - last_report >= rate as usize || at + n >= main {
                last_report = at + n;
                progress(((at + n) as f32 / main.max(1) as f32).min(1.0));
            }
        }
        if again {
            attempt += 1;
            known = host.latencies();
            continue;
        }
        break (l, r, lat);
    };
    l.drain(..lat.min(l.len()));
    r.drain(..lat.min(r.len()));
    if tail == Tail::Auto {
        // End at the last sample above the floor (never before the range).
        let last = (0..l.len())
            .rev()
            .find(|&i| l[i].abs() >= TAIL_FLOOR || r[i].abs() >= TAIL_FLOOR)
            .map(|i| i + 1)
            .unwrap_or(0);
        let keep = last.max(frames).min(l.len());
        l.truncate(keep);
        r.truncate(keep);
    }
    progress(1.0);
    (l, r)
}

fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn apply_gain(l: &mut [f32], r: &mut [f32], g: f32) {
    if g == 1.0 {
        return;
    }
    for x in l.iter_mut().chain(r.iter_mut()) {
        *x *= g;
    }
}

/// Integrated loudness (LUFS) of a stereo signal.
pub fn loudness(l: &[f32], r: &[f32], rate: u32) -> f32 {
    let mut m = crate::engine::dsp::Loudness::new(rate as f32);
    let hop = (rate as usize / 10).max(1);
    let mut hops = Vec::with_capacity(l.len() / hop + 1);
    let n = l.len().min(r.len());
    let mut at = 0;
    while at + hop <= n {
        m.process(&l[at..at + hop], &r[at..at + hop]);
        if let Some(h) = m.new_hop.take() {
            hops.push(h);
        }
        at += hop;
    }
    integrated(&hops)
}

/// The 4x true peak (dBTP) of a stereo signal.
pub fn true_peak_db(l: &[f32], r: &[f32]) -> f32 {
    let mut tp = TruePeak::new();
    tp.process(l, r);
    // Flush the interpolator's history.
    let z = [0.0f32; 16];
    tp.process(&z, &z);
    let peak = l
        .iter()
        .chain(r.iter())
        .fold(tp.peak, |m, x| m.max(x.abs()));
    if peak <= 1e-9 {
        -180.0
    } else {
        20.0 * peak.log10()
    }
}

/// The gain (linear) that brings the signal to `target` LUFS without
/// going above `ceiling` dBTP (-1 unless set), and the loudness before.
fn normalize_gain(l: &[f32], r: &[f32], rate: u32, target: f32, ceiling: f32) -> (f32, (f32, f32)) {
    let before = loudness(l, r, rate);
    if before <= -100.0 {
        return (1.0, (target, before));
    }
    let want = target - before;
    let peak = true_peak_db(l, r);
    let gain = want.min(ceiling - peak);
    (db_to_lin(gain), (target, before))
}

fn finish_norm(n: (f32, f32), g: f32, files: &[(&[f32], &[f32])], rate: u32) -> Normalized {
    let (target, before) = n;
    let gain_db = 20.0 * g.max(1e-9).log10();
    let after = files
        .first()
        .map(|(l, r)| loudness(l, r, rate))
        .unwrap_or(-144.0);
    let true_peak = files
        .iter()
        .map(|(l, r)| true_peak_db(l, r))
        .fold(-180.0f32, f32::max);
    Normalized {
        target,
        before,
        gain_db,
        after,
        true_peak,
        peak_limited: before > -100.0 && gain_db < target - before - 0.01,
    }
}

// 1.11.0 export
/// The tail after a range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tail {
    /// Cut at the end of the range.
    Off,
    /// On until the output has stayed under -90 dBFS for one second (at
    /// most 30 s); the file ends at the last sample above -90 dBFS.
    Auto,
    /// Exactly this many seconds after the end.
    Secs(f64),
}

impl From<bool> for Tail {
    fn from(on: bool) -> Tail {
        if on {
            Tail::Auto
        } else {
            Tail::Off
        }
    }
}

/// The fade (seconds) at the end of an audio clip that `cut_after` stops
/// at a range's end, so the cut never clicks into the tail.
pub const CUT_FADE_SECS: f64 = 0.010;

/// The project as a range ending at beat `end` renders with its tail:
/// clips that start at or after `end` are left out (as a song alone), and
/// clips that play on over it stop there: MIDI clips at `end` (their
/// notes end there and ring out through their release), audio clips
/// `CUT_FADE_SECS` after it with a fade over that time. What plays inside
/// the range is unchanged; the tail is only its effects' ring-out and
/// the instruments' release, never the next part of the song.
pub fn cut_after(p: &Project, end: f64, tm: &TempoMap) -> Project {
    const EPS: f64 = 1e-9;
    let mut q = crate::songs::alone(p, end);
    let fade = (CUT_FADE_SECS * q.sample_rate as f64).round() as u64;
    let end_s = tm.beat_to_sample(end);
    let audio_cut = tm.sample_to_beat(end_s + fade as f64);
    for t in q.tracks.iter_mut() {
        let over: Vec<usize> = t
            .clips
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                let cut = match c.data {
                    crate::model::ClipData::Audio { .. } => audio_cut,
                    crate::model::ClipData::Midi { .. } => end,
                };
                c.start < end - EPS && clip_end(c, tm) > cut + EPS
            })
            .map(|(i, _)| i)
            .collect();
        if over.is_empty() {
            continue;
        }
        let t = Arc::make_mut(t);
        for i in over {
            let c = &t.clips[i];
            let audio = matches!(c.data, crate::model::ClipData::Audio { .. });
            let at = if audio { audio_cut } else { end };
            let (mut left, _) = crate::ops::split_clip(c, at, c.id, tm);
            if let crate::model::ClipData::Audio {
                frames, fade_out, ..
            } = &mut left.data
            {
                *fade_out = fade.min(*frames);
            }
            t.clips[i] = Arc::new(left);
        }
    }
    q
}

/// The loudness the songs meet AS MIXED with LEVEL SONGS: the power
/// average of their integrated loudness (LUFS).
fn mean_lufs(v: &[f32]) -> f32 {
    if v.is_empty() {
        return -23.0;
    }
    let e: f64 = v.iter().map(|x| 10f64.powf(*x as f64 / 10.0)).sum::<f64>() / v.len() as f64;
    (10.0 * e.log10()) as f32
}

/// A rendered piece kept on disk between the passes of AS MIXED (raw
/// little-endian f32, left then right).
fn spill_write(path: &Path, l: &[f32], r: &[f32]) -> Result<(), String> {
    let mut b = Vec::with_capacity(8 + (l.len() + r.len()) * 4);
    b.extend_from_slice(&(l.len() as u64).to_le_bytes());
    for x in l.iter().chain(r.iter()) {
        b.extend_from_slice(&x.to_le_bytes());
    }
    std::fs::write(path, b).map_err(|e| format!("{}: {e}", path.display()))
}

fn spill_read(path: &Path) -> Result<(Vec<f32>, Vec<f32>), String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let bad = || format!("{}: damaged", path.display());
    let n = u64::from_le_bytes(b.get(..8).ok_or_else(bad)?.try_into().map_err(|_| bad())?) as usize;
    if b.len() != 8 + n * 8 {
        return Err(bad());
    }
    let f = |k: usize| f32::from_le_bytes(b[8 + k * 4..12 + k * 4].try_into().unwrap_or([0; 4]));
    Ok(((0..n).map(f).collect(), (n..2 * n).map(f).collect()))
}

/// The final true-peak limiter of LEVEL SONGS (NIRUMASTERLAB's, program
/// dependent release, no drive) over `l`/`r` in place, its look-ahead
/// compensated (the output lines up with the input, same length).
/// Returns the most it took off (dB).
pub fn limit(l: &mut [f32], r: &mut [f32], rate: u32, ceiling: f32) -> f32 {
    use nirumasterlab_core::limiter::Limiter;
    let mut lim = Limiter::new(rate as f32);
    lim.set(true, 0.0, ceiling, LEVEL_RELEASE_MS, true);
    lim.jump();
    let lat = lim.latency();
    let n = l.len().min(r.len());
    for i in 0..n + lat {
        if i % 64 == 0 {
            lim.update_release();
        }
        let (a, b) = if i < n { (l[i], r[i]) } else { (0.0, 0.0) };
        let (ya, yb) = lim.tick(a, b);
        if i >= lat {
            l[i - lat] = ya;
            r[i - lat] = yb;
        }
    }
    lim.peak_gr
}

/// The limiter's release (ms; program dependent around it).
const LEVEL_RELEASE_MS: f32 = 120.0;

/// LEVEL SONGS: bring `l`/`r` to `target` LUFS with the true peak at or
/// under `ceiling`: a gain, and when the peaks go over, the final
/// true-peak limiter, the gain corrected until the loudness is within
/// 0.03 LU (at most 8 rounds). Nothing else is touched: no fades, the
/// tail rings out as rendered. Returns (gain dB, most limited dB).
fn level(l: &mut [f32], r: &mut [f32], rate: u32, target: f32, ceiling: f32) -> (f32, f32) {
    let before = loudness(l, r, rate);
    if before <= -70.0 {
        return (0.0, 0.0);
    }
    let (sl, sr) = (l.to_vec(), r.to_vec());
    let mut g = (target - before).min(MAX_LEVEL_DB);
    let mut limited = 0.0;
    // The last (gain, loudness): the slope for the next step (secant;
    // under the limiter a dB of gain gives less than a dB of loudness).
    let mut last: Option<(f32, f32)> = None;
    for _ in 0..12 {
        l.copy_from_slice(&sl);
        r.copy_from_slice(&sr);
        apply_gain(l, r, db_to_lin(g));
        limited = 0.0;
        if true_peak_db(l, r) > ceiling {
            limited = limit(l, r, rate, ceiling);
        }
        let now = loudness(l, r, rate);
        let miss = target - now;
        if miss.abs() < 0.03 || (g >= MAX_LEVEL_DB && miss > 0.0) {
            break;
        }
        let slope = match last {
            Some((g0, l0)) if (g - g0).abs() > 1e-3 => ((now - l0) / (g - g0)).clamp(0.05, 1.0),
            _ => 1.0,
        };
        last = Some((g, now));
        g = (g + miss / slope).min(MAX_LEVEL_DB);
    }
    (g, limited)
}

/// The most gain LEVEL SONGS gives (dB).
const MAX_LEVEL_DB: f32 = 40.0;

/// RELEASE CHECK of one file (its float samples at `rate`).
fn file_check(name: &str, l: &[f32], r: &[f32], rate: u32, limited: f32) -> FileCheck {
    let mut m = nirumasterlab_core::loudness::Meter::new(rate as f32, 2);
    m.set_true_peak(false);
    m.process(l, r);
    let lufs = m.integrated().max(-120.0);
    let tp = nirumasterlab_core::truepeak::true_peak_db(l, r).max(-120.0);
    let clipped = l.iter().chain(r.iter()).filter(|x| x.abs() >= 1.0).count() as u64;
    let mut c = FileCheck {
        name: name.to_string(),
        seconds: l.len() as f64 / rate.max(1) as f64,
        lufs,
        true_peak: tp,
        lra: m.lra(),
        plr: if lufs > -70.0 { tp - lufs } else { 0.0 },
        clipped,
        limited_db: limited,
        warnings: Vec::new(),
    };
    c.warnings = file_warnings(&c);
    c
}

/// The loudness streaming services play at (LUFS).
pub const STREAMING_LUFS: f32 = -14.0;

/// Plain warnings for one file.
fn file_warnings(c: &FileCheck) -> Vec<String> {
    let mut w = Vec::new();
    if c.lufs <= -70.0 {
        w.push("almost silent".to_string());
        return w;
    }
    if c.clipped > 0 {
        w.push(format!(
            "clips: {} samples at full scale (0 dBFS)",
            c.clipped
        ));
    }
    if c.true_peak > -1.0 + 0.05 {
        w.push(format!(
            "true peak {:.1} dBTP is over -1 dBTP: it can distort as MP3 or on streaming",
            c.true_peak
        ));
    }
    if c.lufs > STREAMING_LUFS + 1.0 {
        w.push(format!(
            "{:.1} LUFS is louder than streaming plays (-14): it is turned down {:.1} dB",
            c.lufs,
            c.lufs - STREAMING_LUFS
        ));
    }
    if c.limited_db > 6.0 {
        w.push(format!(
            "the limiter takes up to {:.1} dB: listen for pumping and soft drums",
            c.limited_db
        ));
    }
    if c.plr < 7.0 {
        w.push(format!(
            "little room for peaks (PLR {:.1} dB): it may sound squashed",
            c.plr
        ));
    }
    w
}

/// Warnings about the files together: songs far apart in loudness.
fn group_warnings(files: &[FileCheck], leveled: bool) -> Vec<String> {
    let loud: Vec<&FileCheck> = files.iter().filter(|c| c.lufs > -70.0).collect();
    let mut w = Vec::new();
    if loud.len() < 2 {
        return w;
    }
    let hi = loud
        .iter()
        .max_by(|a, b| a.lufs.total_cmp(&b.lufs))
        .copied();
    let lo = loud
        .iter()
        .min_by(|a, b| a.lufs.total_cmp(&b.lufs))
        .copied();
    if let (Some(hi), Some(lo)) = (hi, lo) {
        let d = hi.lufs - lo.lufs;
        if d > SONGS_APART_LU {
            w.push(format!(
                "the files differ by {d:.1} LU ({} loudest, {} quietest){}",
                hi.name,
                lo.name,
                if leveled {
                    ""
                } else {
                    ": LEVEL SONGS evens them"
                }
            ));
        }
    }
    w
}

/// Songs further apart than this (LU) get a warning.
pub const SONGS_APART_LU: f32 = 3.0;

/// Write `l`/`r` as `format` at `rate`: WAV 16 and FLAC 16 dithered to
/// 16 bits (TPDF, or noise shaped with `shaped`); the rest as
/// `write_file` (unchanged since 1.10).
fn write_as(
    path: &Path,
    format: ExportFormat,
    rate: u32,
    shaped: bool,
    l: &[f32],
    r: &[f32],
    tags: &crate::mp3::Tags,
) -> Result<(), String> {
    if !format.is_16() {
        return write_file(path, format, rate, l, r, tags);
    }
    let err = |e: String| format!("{}: {e}", path.display());
    let (li, ri) = to_16(l, r, shaped);
    if format == ExportFormat::Flac16 {
        let meta = nirumasterlab_core::flac::FlacMeta {
            vendor: "NIRUDAW".into(),
            tags: Vec::new(),
            picture: None,
        };
        let mut w = nirumasterlab_core::flac::FlacWriter::create(path, rate, 16, 2, &meta, None)
            .map_err(err)?;
        for (a, b) in li.chunks(1 << 16).zip(ri.chunks(1 << 16)) {
            w.write(&[a, b]).map_err(err)?;
        }
        return w.finish().map(|_| ()).map_err(err);
    }
    let n = li.len();
    let data_len = n * 4;
    if data_len as u64 + 36 > u32::MAX as u64 {
        return Err(err("too long for a WAV file (4 GB); use FLAC".into()));
    }
    let mut out = wav_header(rate, 16, false, data_len);
    out.reserve(data_len);
    for i in 0..n {
        out.extend_from_slice(&(li[i] as i16).to_le_bytes());
        out.extend_from_slice(&(ri[i] as i16).to_le_bytes());
    }
    write_atomic(path, &out).map_err(err)
}

/// The seed of the 16-bit dither (fixed: exports are repeatable).
const DITHER16_SEED: u32 = 0x4E49_5255;

/// Float samples to 16-bit integers through NIRUMASTERLAB's dither
/// (`nirumasterlab_core::dither`): TPDF of one LSB each way (the error
/// is LSB/2 RMS, -101.1 dBFS, and does not depend on the signal: no
/// truncation distortion), or the 9-tap F-weighted noise shaping.
/// Digital silence stays silence.
pub fn to_16(l: &[f32], r: &[f32], shaped: bool) -> (Vec<i32>, Vec<i32>) {
    use nirumasterlab_core::dither::{Dither as D16, DitherKind};
    let kind = if shaped {
        DitherKind::Shaped
    } else {
        DitherKind::Tpdf
    };
    let mut d = D16::new(16, kind, DITHER16_SEED);
    let n = l.len().min(r.len());
    let mut li = Vec::with_capacity(n);
    let mut ri = Vec::with_capacity(n);
    for i in 0..n {
        let (a, b) = d.tick(l[i], r[i]);
        li.push((a as f64 * 32768.0).round() as i32);
        ri.push((b as f64 * 32768.0).round() as i32);
    }
    (li, ri)
}

/// The 44-byte header of a stereo WAV file with `data_len` bytes.
fn wav_header(rate: u32, bits: u16, float: bool, data_len: usize) -> Vec<u8> {
    let bytes = (bits / 8) as usize;
    let mut out = Vec::with_capacity(44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&(if float { 3u16 } else { 1 }).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2 * bytes as u32).to_le_bytes());
    out.extend_from_slice(&(2 * bytes as u16).to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    out
}

/// Write `bytes` to a temporary name and rename it into place.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let tmp = path.with_extension("part");
    let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    f.write_all(bytes).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// A deterministic TPDF dither source (+-1 LSB, triangular).
struct Dither(u64);

impl Dither {
    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn tpdf(&mut self) -> f64 {
        self.uniform() - self.uniform()
    }
}

const FULL24: f64 = 8_388_607.0;

/// Float samples to dithered 24-bit integers.
fn to_24(x: &[f32], d: &mut Dither) -> Vec<i32> {
    x.iter()
        .map(|&v| {
            let s = v as f64 * FULL24 + d.tpdf();
            s.round().clamp(-FULL24 - 1.0, FULL24) as i32
        })
        .collect()
}

fn write_file(
    path: &Path,
    format: ExportFormat,
    rate: u32,
    l: &[f32],
    r: &[f32],
    tags: &crate::mp3::Tags,
) -> Result<(), String> {
    let err = |e: String| format!("{}: {e}", path.display());
    let mut d = Dither(0x9E37_79B9_7F4A_7C15);
    match format {
        ExportFormat::Mp3Cbr320 => {
            crate::mp3::write(path, rate, l, r, crate::mp3::Mp3Mode::Cbr320, tags).map_err(err)
        }
        ExportFormat::Mp3V0 => {
            crate::mp3::write(path, rate, l, r, crate::mp3::Mp3Mode::V0, tags).map_err(err)
        }
        // 1.11.0 export: the 16-bit formats (dithered their own way).
        ExportFormat::Wav16 | ExportFormat::Flac16 => {
            write_as(path, format, rate, false, l, r, tags)
        }
        ExportFormat::Wav32f => write_wav(path, rate, 32, true, l, r, &mut d).map_err(err),
        ExportFormat::Wav24 => write_wav(path, rate, 24, false, l, r, &mut d).map_err(err),
        ExportFormat::Flac24 => {
            let li = to_24(l, &mut d);
            let ri = to_24(r, &mut d);
            let meta = nirumasterlab_core::flac::FlacMeta {
                vendor: "NIRUDAW".into(),
                tags: Vec::new(),
                picture: None,
            };
            let mut w =
                nirumasterlab_core::flac::FlacWriter::create(path, rate, 24, 2, &meta, None)
                    .map_err(err)?;
            for (a, b) in li.chunks(1 << 16).zip(ri.chunks(1 << 16)) {
                w.write(&[a, b]).map_err(err)?;
            }
            w.finish().map_err(err)?;
            Ok(())
        }
    }
}

/// A stereo WAV file (24-bit dithered PCM or 32-bit float), written to a
/// temporary name and renamed into place.
fn write_wav(
    path: &Path,
    rate: u32,
    bits: u16,
    float: bool,
    l: &[f32],
    r: &[f32],
    d: &mut Dither,
) -> Result<(), String> {
    let n = l.len().min(r.len());
    let bytes = (bits / 8) as usize;
    let data_len = n * 2 * bytes;
    if data_len as u64 + 36 > u32::MAX as u64 {
        return Err("too long for a WAV file (4 GB); use FLAC".into());
    }
    let mut out = wav_header(rate, bits, float, data_len);
    out.reserve(data_len);
    if float {
        for i in 0..n {
            out.extend_from_slice(&l[i].to_le_bytes());
            out.extend_from_slice(&r[i].to_le_bytes());
        }
    } else {
        let li = to_24(&l[..n], d);
        let ri = to_24(&r[..n], d);
        for i in 0..n {
            out.extend_from_slice(&li[i].to_le_bytes()[..3]);
            out.extend_from_slice(&ri[i].to_le_bytes()[..3]);
        }
    }
    write_atomic(path, &out)
}

/// A name safe for files: letters, digits, `-` and `_` kept, spaces and
/// everything else become `_` (runs collapsed), at most 64 characters,
/// never empty.
pub fn safe_name(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = if c.is_alphanumeric() || c == '-' || c == '_' {
            c
        } else {
            '_'
        };
        if c == '_' && out.ends_with('_') {
            continue;
        }
        out.push(c);
        if out.chars().count() >= 64 {
            break;
        }
    }
    let t = out.trim_matches('_').to_string();
    if t.is_empty() {
        "untitled".into()
    } else {
        t
    }
}

/// The local time now as `YYYYMMDD-HHMMSS` (UTC when the local offset
/// is unknown).
pub fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let t = secs + local_offset(secs);
    let days = t.div_euclid(86400);
    let rem = t.rem_euclid(86400);
    let (y, m, d) = civil(days);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

/// The local UTC offset in seconds (libc's localtime_r).
fn local_offset(secs: i64) -> i64 {
    // SAFETY: localtime_r writes into the zeroed tm we own.
    unsafe {
        let t = secs as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            0
        } else {
            tm.tm_gmtoff
        }
    }
}

/// Days since 1970-01-01 to (year, month, day) (Howard Hinnant's
/// algorithm).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

// 1.11.0 export
/// `nirudaw export DIR ...`: the spec of the command line's flags
/// (`nirudaw --help`; docs/NIRUDAW.md, Export). Songs and parts are
/// numbered from 1 as on screen.
pub fn spec_from_args(args: &[String], p: &Project) -> Result<ExportSpec, String> {
    let has = |f: &str| args.iter().any(|a| a == f);
    let opt = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .map(|i| {
                args.get(i + 1)
                    .map(String::as_str)
                    .ok_or(format!("{f}: a value"))
            })
            .transpose()
    };
    let mut s = ExportSpec {
        what: if has("--stems") {
            ExportWhat::Stems
        } else if has("--album") {
            ExportWhat::Album
        } else {
            ExportWhat::Mix
        },
        format: if has("--flac") {
            ExportFormat::Flac24
        } else if has("--flac16") {
            ExportFormat::Flac16
        } else if has("--wav16") {
            ExportFormat::Wav16
        } else if has("--mp3") {
            ExportFormat::Mp3Cbr320
        } else if has("--mp3-v0") {
            ExportFormat::Mp3V0
        } else if has("--wav32") {
            ExportFormat::Wav32f
        } else {
            ExportFormat::Wav24
        },
        shaped: has("--shaped"),
        level: has("--level-songs"),
        artist: opt("--artist")?.map(str::to_string),
        ..Default::default()
    };
    let num = |f: &str, v: &str| v.trim().parse::<f32>().map_err(|_| format!("{f}: {v}?"));
    if let Some(v) = opt("--normalize")? {
        s.normalize = Some(num("--normalize", v)?);
    }
    if let Some(v) = opt("--gap")? {
        s.gap = num("--gap", v)?.clamp(0.0, 30.0);
    }
    if let Some(v) = opt("--ceiling")? {
        s.ceiling = Some(num("--ceiling", v)?.clamp(-12.0, 0.0));
    }
    if let Some(v) = opt("--rate")? {
        let r = num("--rate", v)?;
        let r = if r < 1000.0 { r * 1000.0 } else { r };
        s.rate = Some(r.round() as u32);
        if !matches!(s.rate, Some(44100 | 48000 | 88200 | 96000)) {
            return Err(format!("--rate: {v}? (44100 or 48000)"));
        }
    }
    if let Some(v) = opt("--tail")? {
        match v.trim().to_ascii_lowercase().as_str() {
            "auto" | "on" => {}
            "off" | "0" | "none" => s.tail = false,
            x => {
                let secs = num("--tail", x.trim_end_matches('s'))?;
                s.tail_secs = Some(secs.clamp(0.0, TAIL_MAX_SECS as f32));
            }
        }
    }
    // 1.17 mix: --versions all|A,C: one file per stored mix version.
    if let Some(v) = opt("--versions")? {
        s.versions = crate::mixversions::pick(p, v)?;
    }
    if let Some(v) = opt("--bundle")? {
        s.bundle = Some(
            Bundle::parse(v).ok_or(format!("--bundle: {v}? (bandcamp, streaming, cd or demo)"))?,
        );
    }
    let pick = |f: &str, v: &str, n: usize| -> Result<Vec<usize>, String> {
        if v.trim().eq_ignore_ascii_case("all") {
            return Ok((0..n).collect());
        }
        let mut out = Vec::new();
        for x in v.split(',').filter(|x| !x.trim().is_empty()) {
            let k: usize = x.trim().parse().map_err(|_| format!("{f}: {x}?"))?;
            if k == 0 || k > n {
                return Err(format!("{f}: no number {k} (the project has {n})"));
            }
            if !out.contains(&(k - 1)) {
                out.push(k - 1);
            }
        }
        Ok(out)
    };
    if let Some(v) = opt("--range")? {
        match v.trim().to_ascii_lowercase().as_str() {
            "project" | "song" | "all" => {}
            "loop" => {
                s.range = Some((p.looping.start, p.looping.end));
                if s.what == ExportWhat::Mix {
                    s.what = ExportWhat::Region;
                }
            }
            "songs" => s.songs = (0..p.songs.len()).collect(),
            "parts" => s.parts = (0..p.parts.len()).collect(),
            x => {
                let (a, b) = x.split_once(':').ok_or(format!(
                    "--range: {v}? (project, loop, songs, parts or BEAT:BEAT)"
                ))?;
                let a: f64 = a.trim().parse().map_err(|_| format!("--range: {v}?"))?;
                let b: f64 = b.trim().parse().map_err(|_| format!("--range: {v}?"))?;
                if b <= a || a < 0.0 {
                    return Err(format!("--range: {v}: the end must come after the start"));
                }
                s.range = Some((a, b));
                if s.what == ExportWhat::Mix {
                    s.what = ExportWhat::Region;
                }
            }
        }
    }
    if let Some(v) = opt("--songs")? {
        s.songs = pick("--songs", v, p.songs.len())?;
    }
    if let Some(v) = opt("--parts")? {
        s.parts = pick("--parts", v, p.parts.len())?;
    }
    if (has("--range") || has("--songs")) && s.what == ExportWhat::Album && s.songs.is_empty() {
        s.songs = (0..p.songs.len()).collect();
    }
    if !s.songs.is_empty() && s.what == ExportWhat::Mix {
        s.what = ExportWhat::Album;
    }
    if (s.songs.is_empty() && has("--songs")) || (s.parts.is_empty() && has("--parts")) {
        return Err("Nothing to export: no songs or parts chosen".into());
    }
    Ok(s)
}

/// RELEASE CHECK as text (the CLI): a line per file and the warnings.
pub fn check_text(c: &ReleaseCheck) -> String {
    let mut out = String::new();
    out.push_str(if c.written {
        "RELEASE CHECK (as written)\n"
    } else {
        "RELEASE CHECK (before export)\n"
    });
    for f in &c.files {
        out.push_str(&format!(
            "  {:<36} {:>6.1} LUFS {:>6.1} dBTP  LRA {:>4.1} LU  PLR {:>4.1} dB  {}\n",
            f.name,
            f.lufs,
            f.true_peak,
            f.lra,
            f.plr,
            crate::tempo::format_secs(f.seconds)
        ));
        for w in &f.warnings {
            out.push_str(&format!("    ! {w}\n"));
        }
    }
    for w in &c.warnings {
        out.push_str(&format!("  ! {w}\n"));
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engine::media::write_wav_f32;
    use crate::model::*;
    use crate::ops::{apply, Op};

    pub fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nirudaw-export-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(d.join("media")).unwrap();
        d
    }

    fn op(p: &mut Project, o: Op) {
        apply(p, &o).unwrap_or_else(|e| panic!("{o:?}: {e}"));
    }

    fn id_of(p: &Project, name: &str) -> u32 {
        p.tracks.iter().find(|t| t.name == name).unwrap().id
    }

    /// An audio clip (a 1 s 440 Hz tone, dry), an instrument (NIRUSYNTH,
    /// two notes) sending to a reverb bus (NIRUVERB). 120 BPM: 2 beats.
    pub fn small_project(dir: &Path) -> Project {
        let x: Vec<f32> = (0..48000)
            .map(|i| 0.3 * (i as f32 * 440.0 * std::f32::consts::TAU / 48000.0).sin())
            .collect();
        write_wav_f32(&dir.join("media/tone.wav"), 48000, &[&x]).unwrap();
        let mut p = Project::new("Small: test/1");
        for (kind, name, plugin) in [
            (TrackKind::Audio, "TONE", None),
            (TrackKind::Instrument, "SYNTH", Some("nirusynth")),
            (TrackKind::Bus, "ROOM", None),
        ] {
            op(
                &mut p,
                Op::AddTrack {
                    kind,
                    name: name.into(),
                    plugin: plugin.map(String::from),
                    index: None,
                },
            );
        }
        let (tone, synth, room) = (id_of(&p, "TONE"), id_of(&p, "SYNTH"), id_of(&p, "ROOM"));
        op(
            &mut p,
            Op::AddSlot {
                track: room,
                plugin: "niruverb".into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        );
        op(
            &mut p,
            Op::AddSend {
                track: synth,
                to: room,
                level_db: 0.0,
                pre: false,
            },
        );
        op(
            &mut p,
            Op::AddClip {
                track: tone,
                clip: Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: 0,
                    start: 0.0,
                    name: "tone".into(),
                    mute: false,
                    take: 0,
                    data: ClipData::Audio {
                        frames: 48000,
                        takes: vec![AudioTake {
                            file: "media/tone.wav".into(),
                            src: 0,
                        }],
                        fade_in: 0,
                        fade_out: 480,
                        gain_db: 0.0,
                        fade_curve: 0,
                        looped: None,
                        ext: Default::default(),
                    },
                },
            },
        );
        op(
            &mut p,
            Op::AddClip {
                track: synth,
                clip: Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: 0,
                    start: 0.0,
                    name: "notes".into(),
                    mute: false,
                    take: 0,
                    data: ClipData::Midi {
                        looped: None,
                        len: 2.0,
                        takes: vec![MidiTake {
                            notes: vec![Note(0.0, 0.5, 60, 100, 0), Note(1.0, 0.5, 67, 100, 0)],
                            cc: vec![],
                        }],
                    },
                },
            },
        );
        p
    }

    fn spec(what: ExportWhat, format: ExportFormat) -> ExportSpec {
        ExportSpec {
            what,
            format,
            ..Default::default()
        }
    }

    fn read(path: &Path) -> (Vec<f32>, Vec<f32>, u32) {
        if path.extension().is_some_and(|e| e == "flac") {
            let (c, rate) = niruaudio::audiofile::decode(path).unwrap();
            (c[0].clone(), c[1].clone(), rate)
        } else {
            let w = niruaudio::wav::parse(&std::fs::read(path).unwrap()).unwrap();
            assert_eq!(w.file_channels, 2);
            (w.channels[0].clone(), w.channels[1].clone(), w.sample_rate)
        }
    }

    /// 1.5.0: an export on worker threads is the same bit for bit as one
    /// on a single thread (busses, sends, instruments, effects,
    /// automation), whatever the number of workers.
    #[test]
    fn a_plugin_that_loads_in_the_background_exports_on_one_thread() {
        let d = tmp("onethread");
        let mut p = small_project(&d);
        // NIRUVERB builds nothing off the audio thread: workers are used.
        assert_eq!(background_plugin(&p), None);
        assert_eq!(workers_with(&p, 3), 3);
        let room = id_of(&p, "ROOM");
        p.track_mut(room).unwrap().fx[0].plugin = "niruspace".into();
        let name = crate::plugins::find("niruspace").unwrap().name;
        assert_eq!(background_plugin(&p), Some(name));
        assert_eq!(workers_with(&p, 3), 0);
        // The same on the master.
        let mut q = small_project(&d);
        q.master.fx.push(crate::model::Slot {
            id: 999,
            plugin: "nirusample".into(),
            state: String::new(),
            bypass: false,
        });
        assert_eq!(workers_with(&q, 5), 0);
        let r = Report {
            files: vec![d.join("a.wav")],
            one_thread: Some(name),
            ..Report::default()
        };
        assert_eq!(
            r.message(),
            format!("Exported a.wav (one thread: {name} loads in the background)")
        );
        // The export itself says so whenever workers were possible.
        let spec = spec(ExportWhat::Mix, ExportFormat::Wav24);
        let rep = export_report(&p, &d, &spec, &mut |_| {}).unwrap();
        assert_eq!(rep.one_thread, one_thread_note(&p));
        assert_eq!(rep.one_thread.is_some(), export_workers() > 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn export_threads_render_bit_identical() {
        let d = tmp("threads");
        let mut p = small_project(&d);
        // Plugins with fixed DSP only (none from LOADS_IN_BACKGROUND),
        // so the comparison is about the threads alone.
        let room = id_of(&p, "ROOM");
        let verb = p.track(room).unwrap().fx[0].id;
        op(&mut p, Op::RemoveSlot { id: verb });
        op(
            &mut p,
            Op::AddSlot {
                track: room,
                plugin: "nirudelay".into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        );
        for (k, plugin) in [
            "nirusynth",
            "nirudrone",
            "nirusvartsynth",
            "nirusynth",
            "nirudrone",
        ]
        .into_iter()
        .enumerate()
        {
            op(
                &mut p,
                Op::AddTrack {
                    kind: TrackKind::Instrument,
                    name: format!("I{k}"),
                    plugin: Some(plugin.into()),
                    index: None,
                },
            );
            let id = id_of(&p, &format!("I{k}"));
            for fx in ["nirutape", "nirucomp"] {
                op(
                    &mut p,
                    Op::AddSlot {
                        track: id,
                        plugin: fx.into(),
                        instrument: false,
                        index: None,
                        state: String::new(),
                    },
                );
            }
            op(
                &mut p,
                Op::AddSend {
                    track: id,
                    to: room,
                    level_db: -6.0,
                    pre: k % 2 == 0,
                },
            );
            op(
                &mut p,
                Op::AddClip {
                    track: id,
                    clip: Clip {
                        color: None,
                        comp: Vec::new(),
                        x: Default::default(),
                        id: 0,
                        start: 0.25 * k as f64,
                        name: String::new(),
                        mute: false,
                        take: 0,
                        data: ClipData::Midi {
                            looped: None,
                            len: 4.0,
                            takes: vec![MidiTake {
                                notes: (0..8)
                                    .map(|n| {
                                        Note(
                                            n as f64 * 0.5,
                                            0.4,
                                            48 + (n * 5 + k as u8) % 30,
                                            90,
                                            0,
                                        )
                                    })
                                    .collect(),
                                cc: vec![],
                            }],
                        },
                    },
                },
            );
            op(
                &mut p,
                Op::SetLane {
                    track: id,
                    lane: Lane {
                        target: Target::Volume,
                        points: vec![(0.0, -12.0), (3.0, 0.0)],
                        on: true,
                    },
                },
            );
        }
        let frames = 48000 * 3;
        let one = render_on(&p, &d, None, 0, frames, true, &mut |_| {}, 0);
        assert!(one.0.iter().any(|x| x.abs() > 1e-3), "it plays");
        let again = render_on(&p, &d, None, 0, frames, true, &mut |_| {}, 0);
        assert!(one == again, "the plugins render the same twice");
        for workers in [1, 3, 7] {
            let many = render_on(&p, &d, None, 0, frames, true, &mut |_| {}, workers);
            assert_eq!(one.0.len(), many.0.len(), "{workers} workers: length");
            let same = one
                .0
                .iter()
                .zip(&many.0)
                .chain(one.1.iter().zip(&many.1))
                .all(|(a, b)| a.to_bits() == b.to_bits());
            assert!(same, "{workers} workers: not bit identical");
        }
        // A stem (one track and the busses it feeds) too.
        let i0 = id_of(&p, "I0");
        let a = render_on(&p, &d, Some(i0), 0, frames, false, &mut |_| {}, 0);
        let b = render_on(&p, &d, Some(i0), 0, frames, false, &mut |_| {}, 5);
        assert!(a
            .0
            .iter()
            .zip(&b.0)
            .all(|(x, y)| x.to_bits() == y.to_bits()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn mix_in_three_formats_reads_back() {
        let d = tmp("mix");
        let p = small_project(&d);
        let mut files = Vec::new();
        let mut last = 0.0;
        for f in [
            ExportFormat::Wav32f,
            ExportFormat::Wav24,
            ExportFormat::Flac24,
        ] {
            let mut prog = Vec::new();
            let got = export(&p, &d, &spec(ExportWhat::Mix, f), &mut |x| prog.push(x)).unwrap();
            assert_eq!(got.len(), 1);
            assert!(got[0].starts_with(d.join("export")));
            let name = got[0].file_name().unwrap().to_string_lossy().into_owned();
            assert!(name.starts_with("Small_test_1-"), "{name}");
            assert!(prog.windows(2).all(|w| w[0] <= w[1]), "{prog:?}");
            assert_eq!(prog.last(), Some(&1.0));
            files.push(got[0].clone());
            last = prog.len() as f32;
        }
        assert!(last > 1.0);
        let (fl, fr, rate) = read(&files[0]);
        assert_eq!(rate, 48000);
        // Longer than the 1 s of material: the reverb tail.
        assert!(fl.len() > 48000 + 4800, "{}", fl.len());
        assert!(fl.len() < 48000 * 31);
        assert!(fl.iter().any(|v| v.abs() > 0.05));
        // The tone is there at the start (the look-ahead was removed): the
        // first 100 samples are not silent.
        assert!(fl[..100].iter().any(|v| v.abs() > 0.01));
        for f in &files[1..] {
            let (l, r, rate) = read(f);
            assert_eq!(rate, 48000);
            assert_eq!(l.len(), fl.len(), "{}", f.display());
            let err = l
                .iter()
                .zip(&fl)
                .chain(r.iter().zip(&fr))
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            // 24-bit with dither: within a few LSB.
            assert!(err < 4.0 / 8_388_607.0 + 1e-6, "{} {err}", f.display());
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn stems_carry_their_tails() {
        let d = tmp("stems");
        let p = small_project(&d);
        let out = d.join("elsewhere");
        let mut s = spec(ExportWhat::Stems, ExportFormat::Wav32f);
        s.dir = Some(out.clone());
        let files = export(&p, &d, &s, &mut |_| {}).unwrap();
        assert_eq!(files.len(), 3);
        let names: Vec<String> = files
            .iter()
            .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["01-TONE.wav", "02-SYNTH.wav", "03-ROOM.wav"]);
        let folder = files[0].parent().unwrap();
        assert_eq!(folder.parent().unwrap(), out);
        assert!(folder
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("Small_test_1-stems-"));
        let tone = read(&files[0]).0;
        let synth = read(&files[1]).0;
        let room = read(&files[2]).0;
        // The dry clip ends with the clip; the reverb rings on.
        assert!(tone.len() <= 48000 + 64, "{}", tone.len());
        assert!(
            room.len() > tone.len() + 4800,
            "{} {}",
            room.len(),
            tone.len()
        );
        // The synth's stem has its reverb (its send) along.
        assert!(synth.len() > 48000 + 4800, "{}", synth.len());
        // The tone stem is only the tone: it is the clip (centre pan of a
        // mono source, no master): compare with the source after the pan.
        let peak = tone.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.15 && peak < 0.31, "{peak}");
        // The room stem has no tone: nothing sends the tone there.
        let room_peak = room.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(room_peak > 1e-3);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn an_album_is_one_file_per_song_with_its_own_tail() {
        let d = tmp("album");
        let mut p = small_project(&d);
        // A second song 4 s later: the tone again.
        let tone = id_of(&p, "TONE");
        let mut c = (*p.track(tone).unwrap().clips[0]).clone();
        c.id = 0;
        c.start = 8.0;
        op(
            &mut p,
            Op::AddClip {
                track: tone,
                clip: c,
            },
        );
        let mut s = spec(ExportWhat::Album, ExportFormat::Wav32f);
        assert!(export(&p, &d, &s, &mut |_| {}).is_err(), "no songs yet");
        op(
            &mut p,
            Op::SetSongs {
                songs: vec![
                    Song {
                        name: "First Light".into(),
                        start: 0.0,
                        end: 2.0,
                        ..Default::default()
                    },
                    Song {
                        name: "Second/Song".into(),
                        start: 8.0,
                        end: 10.0,
                        ..Default::default()
                    },
                ],
            },
        );
        s.tail = false;
        s.gap = 1.0;
        let files = export(&p, &d, &s, &mut |_| {}).unwrap();
        let names: Vec<String> = files
            .iter()
            .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["01 First Light.wav", "02 Second Song.wav"]);
        assert!(files[0]
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("Small_test_1-album-"));
        // 2 beats at 120 BPM, then the 1 s gap (not after the last).
        let a = read(&files[0]).0;
        let b = read(&files[1]).0;
        assert_eq!(a.len(), 48000 + 48000);
        assert_eq!(b.len(), 48000);
        assert!(a[48000..].iter().all(|v| *v == 0.0));
        assert!(
            b[..100].iter().any(|v| v.abs() > 0.01),
            "the second song's tone"
        );
        // With the tail: the first song rings out, but never reaches the
        // second song's tone 4 s later.
        s.tail = true;
        s.gap = 0.0;
        let files = export(&p, &d, &s, &mut |_| {}).unwrap();
        let a = read(&files[0]).0;
        assert!(a.len() > 48000, "{}", a.len());
        let late = a.iter().skip(4 * 48000).fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(late < 0.05, "{late}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn region_and_no_tail() {
        let d = tmp("region");
        let mut p = small_project(&d);
        p.looping = Range {
            on: false,
            start: 1.0,
            end: 1.5,
        };
        let mut s = spec(ExportWhat::Region, ExportFormat::Wav32f);
        s.tail = false;
        let files = export(&p, &d, &s, &mut |_| {}).unwrap();
        let name = files[0].file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.contains("-region-"), "{name}");
        let (l, _, _) = read(&files[0]);
        assert_eq!(l.len(), 12000);
        // An explicit range wins.
        s.range = Some((0.5, 0.0));
        let files = export(&p, &d, &s, &mut |_| {}).unwrap();
        assert_eq!(read(&files[0]).0.len(), 12000);
        s.range = Some((3.0, 3.0));
        assert!(export(&p, &d, &s, &mut |_| {}).is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn normalize_hits_the_target_under_the_peak_limit() {
        let d = tmp("norm");
        let p = small_project(&d);
        let mut s = spec(ExportWhat::Mix, ExportFormat::Wav32f);
        s.normalize = Some(-23.0);
        let r = export_report(&p, &d, &s, &mut |_| {}).unwrap();
        let n = r.normalized.clone().unwrap();
        assert!(!n.peak_limited, "{n:?}");
        let (l, rr, _) = read(&r.files[0]);
        let lufs = loudness(&l, &rr, 48000);
        assert!((lufs + 23.0).abs() < 0.5, "{lufs} {n:?}");
        assert!(true_peak_db(&l, &rr) <= -1.0 + 0.01);
        assert!(r.message().contains("LUFS"));
        // A target too loud for -1 dBTP: held back.
        s.normalize = Some(-3.0);
        s.format = ExportFormat::Flac24;
        let r = export_report(&p, &d, &s, &mut |_| {}).unwrap();
        let n = r.normalized.clone().unwrap();
        assert!(n.peak_limited, "{n:?}");
        let (l, rr, _) = read(&r.files[0]);
        assert!(
            true_peak_db(&l, &rr) <= -1.0 + 0.02,
            "{}",
            true_peak_db(&l, &rr)
        );
        assert!(loudness(&l, &rr, 48000) < -3.5);
        assert!(r.message().contains("held back"));
        // Stems: one gain for all, every stem and the mix under -1 dBTP.
        let mut s = spec(ExportWhat::Stems, ExportFormat::Wav24);
        s.normalize = Some(-14.0);
        let r = export_report(&p, &d, &s, &mut |_| {}).unwrap();
        assert_eq!(r.files.len(), 3);
        for f in &r.files {
            let (l, rr, _) = read(f);
            assert!(true_peak_db(&l, &rr) <= -1.0 + 0.02, "{}", f.display());
        }
        let n = r.normalized.unwrap();
        assert!(n.after <= -14.0 + 0.5, "{n:?}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn names_and_dates() {
        assert_eq!(safe_name("Ensamverk 01"), "Ensamverk_01");
        assert_eq!(safe_name("a/b\\c:d"), "a_b_c_d");
        assert_eq!(safe_name("  ..  "), "untitled");
        assert_eq!(safe_name("Bläck & Öl"), "Bläck_Öl");
        assert_eq!(safe_name(&"x".repeat(100)).len(), 64);
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_453), (2025, 12, 31));
        assert_eq!(civil(19_782), (2024, 2, 29));
        let s = stamp();
        assert_eq!(s.len(), 15);
        assert_eq!(&s[8..9], "-");
    }

    #[test]
    fn dither_is_small_and_centred() {
        let mut d = Dither(1);
        let x = vec![0.0f32; 100_000];
        let v = to_24(&x, &mut d);
        assert!(v.iter().all(|&s| (-1..=1).contains(&s)));
        let mean = v.iter().map(|&s| s as f64).sum::<f64>() / v.len() as f64;
        assert!(mean.abs() < 0.01);
        assert_eq!(to_24(&[1.5, -1.5], &mut d), vec![8_388_607, -8_388_608]);
    }

    /// A song part duplicated with DUPLICATE PART (Op::CopyTime to its
    /// end) sounds exactly like the original section: every track's
    /// clips (an audio clip across the part's start cut there, a synth
    /// clip), the volume automation and a tempo ramp inside the part.
    #[test]
    fn a_duplicated_part_renders_like_the_original_section() {
        let d = tmp("part");
        let mut p = small_project(&d);
        let tone_id = id_of(&p, "TONE");
        let synth = id_of(&p, "SYNTH");
        // Nothing of the small song before the part sounds into it.
        for t in &mut p.tracks {
            let t = Arc::make_mut(t);
            t.clips.clear();
            t.sends.clear();
        }
        // A 2 s noise-coloured tone (the copy must read the same frames).
        let x: Vec<f32> = (0..96000)
            .map(|i| {
                let t = i as f32 / 48000.0;
                0.15 * (t * 220.0 * std::f32::consts::TAU).sin()
                    + 0.05 * (t * 1234.5 * std::f32::consts::TAU).sin()
            })
            .collect();
        write_wav_f32(&d.join("media/long.wav"), 48000, &[&x]).unwrap();
        let audio = |start: f64| Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start,
            name: "long".into(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames: 96000,
                takes: vec![AudioTake {
                    file: "media/long.wav".into(),
                    src: 0,
                }],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        };
        // Across the part's start (6..10) and inside it (14..).
        for b in [6.0, 14.0] {
            op(
                &mut p,
                Op::AddClip {
                    track: tone_id,
                    clip: audio(b),
                },
            );
        }
        op(
            &mut p,
            Op::AddClip {
                track: synth,
                clip: Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: 0,
                    start: 8.0,
                    name: "notes".into(),
                    mute: false,
                    take: 0,
                    data: ClipData::Midi {
                        looped: None,
                        len: 16.0,
                        takes: vec![MidiTake {
                            notes: vec![
                                Note(0.0, 1.0, 60, 90, 0),
                                Note(3.0, 2.0, 64, 80, 0),
                                Note(7.5, 1.0, 67, 100, 0),
                                Note(11.0, 1.5, 72, 70, 0),
                            ],
                            cc: vec![],
                        }],
                    },
                },
            },
        );
        // The audio's volume rises through the part; the tempo ramps
        // 100 -> 140 inside it (120 around it).
        p.track_mut(tone_id).unwrap().automation.push(Lane {
            target: Target::Volume,
            points: vec![(8.0, -12.0), (20.0, 0.0)],
            on: true,
        });
        p.time.tempo = vec![
            TempoPoint {
                beat: 0.0,
                bpm: 120.0,
                ramp: false,
            },
            TempoPoint {
                beat: 12.0,
                bpm: 100.0,
                ramp: true,
            },
            TempoPoint {
                beat: 20.0,
                bpm: 140.0,
                ramp: false,
            },
            TempoPoint {
                beat: 24.0,
                bpm: 120.0,
                ramp: false,
            },
        ];
        p.parts.push(Part {
            id: 900,
            name: "CHORUS".into(),
            start: 8.0,
            end: 24.0,
            hold: false,
            change: Change::Bar,
            fade_ms: 0,
            color: 3,
        });
        let mut q = p.clone();
        op(
            &mut q,
            Op::CopyTime {
                start: 8.0,
                end: 24.0,
                to: 24.0,
            },
        );
        assert_eq!(
            q.parts.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
            vec!["CHORUS", "CHORUS 2"]
        );
        let tm = TempoMap::new(&q.time, q.sample_rate);
        let f = |b: f64| tm.beat_to_sample(b).round() as usize;
        let (a0, a1, b0, b1) = (f(8.0), f(24.0), f(24.0), f(40.0));
        // As long as the original (to a sample of rounding).
        assert!((a1 - a0).abs_diff(b1 - b0) <= 1);
        let n = (a1 - a0).min(b1 - b0);
        let loud = |v: &[f32]| v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        // The audio track with its automation: the same samples (a clip
        // may land a sample off where beats fall between samples).
        let (lt, rt) = render(&q, &d, Some(tone_id), 0, f(44.0), false, &mut |_| {});
        assert!(loud(&lt[a0..a0 + n]) > 0.05, "the section sounds");
        let block_err = |x: &[f32], y: &[f32]| {
            x.chunks(256)
                .zip(y.chunks(256))
                .enumerate()
                .map(|(bi, (cx, _))| {
                    let at = bi * 256;
                    [-1i64, 0, 1]
                        .iter()
                        .map(|&sh| {
                            (0..cx.len())
                                .filter_map(|i| {
                                    let j = (at + i) as i64 + sh;
                                    (j >= 0 && (j as usize) < y.len())
                                        .then(|| (cx[i] - y[j as usize]).abs())
                                })
                                .fold(0.0f32, f32::max)
                        })
                        .fold(f32::MAX, f32::min)
                })
                .fold(0.0f32, f32::max)
        };
        let e = block_err(&lt[a0..a0 + n], &lt[b0..b0 + n])
            .max(block_err(&rt[a0..a0 + n], &rt[b0..b0 + n]));
        assert!(e < 1e-3, "the audio copy differs by {e}");
        // The ramp of the volume (-12 dB at the start, 0 dB from beat 20)
        // is in the copy: quieter at its start than at its end.
        let early = loud(&lt[b0..b0 + 4800]);
        let late = loud(&lt[f(32.0)..f(32.0) + 4800]);
        assert!(late > early * 2.0, "{early} {late}");
        // The whole mix with the synth: the same loudness, 20 ms at a time
        // (a synth's free-running parts make the samples themselves differ).
        let (l, _) = render(&q, &d, None, 0, f(44.0), false, &mut |_| {});
        assert!(
            loud(&l[a1 - 4800..a1]) < 1e-3,
            "nothing rings into the copy"
        );
        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        for w in (0..n - 960).step_by(960) {
            let (x, y) = (rms(&l[a0 + w..a0 + w + 960]), rms(&l[b0 + w..b0 + w + 960]));
            assert!((x - y).abs() <= 0.1 * x.max(y) + 2e-3, "at {w}: {x} vs {y}");
        }
        // The original section is what it was before the copy.
        let (l0, _) = render(&p, &d, None, 0, f(24.0), false, &mut |_| {});
        let err0 = (0..n)
            .map(|i| (l[a0 + i] - l0[a0 + i]).abs())
            .fold(0.0f32, f32::max);
        assert!(err0 < 1e-5, "the original changed by {err0}");
        let _ = std::fs::remove_dir_all(d);
    }

    /// Notes with a chance render the same every time (the same notes
    /// play), some of them are left out, and a chance of 100 % plays them
    /// all. A ratchet plays its repeats.
    #[test]
    fn chance_renders_the_same_every_time_and_ratchets_repeat() {
        let d = tmp("chance");
        let mut p = small_project(&d);
        let synth = id_of(&p, "SYNTH");
        for t in &mut p.tracks {
            let t = Arc::make_mut(t);
            t.clips.clear();
            t.sends.clear();
        }
        // 16 short notes, one every 2 beats (1 s at 120 BPM).
        let clip = |chance: u8, ratchet: u8| {
            let notes = (0..16)
                .map(|i| {
                    let mut n = Note(i as f64 * 2.0, 0.5, 72, 110, 0);
                    n.set_chance(chance);
                    n.set_ratchet(ratchet);
                    n
                })
                .collect();
            Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: 0.0,
                name: "dice".into(),
                mute: false,
                take: 0,
                data: ClipData::Midi {
                    looped: None,
                    len: 32.0,
                    takes: vec![MidiTake { notes, cc: vec![] }],
                },
            }
        };
        let render = |p: &Project| {
            let mut s = spec(ExportWhat::Mix, ExportFormat::Wav32f);
            s.tail = false;
            let got = export(p, &d, &s, &mut |_| {}).unwrap();
            let (l, _, _) = read(&got[0]);
            let _ = std::fs::remove_file(&got[0]);
            l
        };
        let rms = |x: &[f32], a: usize, b: usize| {
            let b = b.min(x.len());
            if a >= b {
                return 0.0;
            }
            (x[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a) as f32).sqrt()
        };
        // Which of the 16 notes sound: the 60 ms after the onset is much
        // louder than the 60 ms before it.
        let played = |x: &[f32]| -> Vec<bool> {
            (0..16)
                .map(|i| {
                    let on = i * 48000;
                    let after = rms(x, on + 240, on + 2880);
                    let before = rms(x, on.saturating_sub(2880), on);
                    after > 0.01 && after > before * 2.0
                })
                .collect()
        };
        let with = |p: &Project, c: Clip| {
            let mut q = p.clone();
            op(
                &mut q,
                Op::AddClip {
                    track: synth,
                    clip: c,
                },
            );
            q
        };
        let all = played(&render(&with(&p, clip(100, 1))));
        assert!(all.iter().all(|x| *x), "{all:?}");
        let half = with(&p, clip(50, 1));
        let a = played(&render(&half));
        let b = played(&render(&half));
        assert_eq!(a, b, "the same notes play in every render");
        let n = a.iter().filter(|x| **x).count();
        assert!((3..=13).contains(&n), "{n} of 16 played: {a:?}");
        let none = played(&render(&with(&p, clip(0, 1))));
        assert!(none.iter().all(|x| !*x), "{none:?}");
        // A ratchet of 4: four onsets inside each note (every 1/8 beat).
        let x = render(&with(&p, clip(100, 4)));
        for k in 0..4 {
            let on = (k as f64 * 0.125 * 24000.0) as usize;
            let after = rms(&x, on + 240, on + 1440);
            assert!(after > 0.01, "hit {k} of the ratchet: {after}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    // ----- 1.11.0 export -----

    /// A sine sample (`f` Hz at 48 kHz) with an exact phase (f64).
    fn sine(i: usize, f: f64, amp: f32) -> f32 {
        amp * ((i as f64 * f / 48000.0).fract() * std::f64::consts::TAU).sin() as f32
    }

    /// A mono media file `name` at 48 kHz from `f(i)`.
    fn media(dir: &Path, name: &str, n: usize, f: impl Fn(usize) -> f32) -> String {
        let x: Vec<f32> = (0..n).map(f).collect();
        write_wav_f32(&dir.join("media").join(name), 48000, &[&x]).unwrap();
        format!("media/{name}")
    }

    /// An audio clip of `file` (`frames` long) at beat `start`.
    fn audio_clip(file: &str, start: f64, frames: u64, fades: u64) -> Clip {
        Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start,
            name: file.into(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames,
                takes: vec![AudioTake {
                    file: file.into(),
                    src: 0,
                }],
                fade_in: fades,
                fade_out: fades,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        }
    }

    /// A project with one dry audio track (no plugins anywhere) named
    /// `name`, 120 BPM at 48 kHz.
    fn dry_project(name: &str) -> (Project, u32) {
        let mut p = Project::new(name);
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: "A".into(),
                plugin: None,
                index: None,
            },
        );
        let id = id_of(&p, "A");
        (p, id)
    }

    fn add(p: &mut Project, track: u32, c: Clip) {
        op(p, Op::AddClip { track, clip: c });
    }

    /// Drum-like material (a decaying 55 Hz kick with a click every half
    /// second over a quiet bass): a high crest factor, so loud targets
    /// need the limiter.
    fn drums(i: usize, gain: f32) -> f32 {
        let t = i as f32 / 48000.0;
        let k = t % 0.5;
        let kick = (-k * 18.0).exp() * (k * 55.0 * std::f32::consts::TAU).sin();
        let click = (-k * 400.0).exp() * ((i * 7919 % 97) as f32 / 48.0 - 1.0);
        let bass = 0.05 * (t * 82.4 * std::f32::consts::TAU).sin();
        gain * (0.8 * kick + 0.3 * click + bass)
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    /// The power of `x` at `f` Hz (Hann window, Goertzel), relative.
    fn tone_power(x: &[f64], rate: f64, f: f64) -> f64 {
        let n = x.len();
        let w = 2.0 * std::f64::consts::PI * f / rate;
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for (i, v) in x.iter().enumerate() {
            let h = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
            let s0 = v * h + 2.0 * w.cos() * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2) / (n as f64 * n as f64)
    }

    /// The default MIX export (WAV 24, tail AUTO, as mixed) is the render
    /// written exactly as before 1.11.0: the same bytes.
    #[test]
    fn the_default_paths_write_the_same_bytes_as_before() {
        let d = tmp("same");
        let p = small_project(&d);
        let tm = TempoMap::new(&p.time, p.sample_rate);
        let frames = tm.beat_to_sample(p.end_beat(&tm)).round() as usize;
        let (l, r) = render(&offline_copy(&p), &d, None, 0, frames, true, &mut |_| {});
        for f in [
            ExportFormat::Wav24,
            ExportFormat::Wav32f,
            ExportFormat::Flac24,
        ] {
            let want = d.join(format!("want.{}", f.ext()));
            write_file(&want, f, 48000, &l, &r, &crate::mp3::Tags::default()).unwrap();
            let got = export(&p, &d, &spec(ExportWhat::Mix, f), &mut |_| {}).unwrap();
            assert_eq!(
                std::fs::read(&want).unwrap(),
                std::fs::read(&got[0]).unwrap(),
                "{f:?}"
            );
        }
        // An album song: its own render (songs::alone) written as before.
        let mut q = small_project(&d);
        op(
            &mut q,
            Op::SetSongs {
                songs: vec![Song {
                    name: "One".into(),
                    start: 0.0,
                    end: 2.0,
                    ..Default::default()
                }],
            },
        );
        let (l, r) = render(
            &offline_copy(&crate::songs::alone(&q, 2.0)),
            &d,
            None,
            0,
            48000,
            true,
            &mut |_| {},
        );
        let want = d.join("song.wav");
        write_file(
            &want,
            ExportFormat::Wav24,
            48000,
            &l,
            &r,
            &crate::mp3::Tags::default(),
        )
        .unwrap();
        let got = export(
            &q,
            &d,
            &spec(ExportWhat::Album, ExportFormat::Wav24),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            std::fs::read(&want).unwrap(),
            std::fs::read(&got[0]).unwrap()
        );
        let _ = std::fs::remove_dir_all(d);
    }

    /// WAV 16 and FLAC 16: TPDF dither of one LSB each way. The error is
    /// LSB/2 RMS (-101.1 dBFS), centred, and does not follow the signal:
    /// a sine of a few LSB keeps no harmonics (plain rounding makes
    /// them), and digital silence stays silence. Shaped dither moves the
    /// noise up: less of it below 4 kHz.
    #[test]
    fn sixteen_bit_dither_has_no_truncation_distortion_and_the_right_noise() {
        let n = 1 << 16;
        let rate = 48000.0;
        let lsb = 1.0 / 32768.0;
        // 1 kHz: 48 samples a period, so rounding alone repeats its error
        // every period and makes harmonics.
        let f0 = 1000.0;
        let x: Vec<f32> = (0..n)
            .map(|i| (3.3 * lsb * (2.0 * std::f64::consts::PI * f0 * i as f64 / rate).sin()) as f32)
            .collect();
        let (li, _) = to_16(&x, &x, false);
        let err: Vec<f64> = li
            .iter()
            .zip(&x)
            .map(|(q, v)| *q as f64 / 32768.0 - *v as f64)
            .collect();
        let e_rms = (err.iter().map(|e| e * e).sum::<f64>() / n as f64).sqrt();
        assert!(
            (e_rms / lsb - 0.5).abs() < 0.03,
            "error RMS {} LSB",
            e_rms / lsb
        );
        let mean = err.iter().sum::<f64>() / n as f64;
        assert!(mean.abs() < 0.01 * lsb, "{mean}");
        // No harmonics: rounding alone repeats its error every period, all
        // of it on the harmonics; with the dither they hold only noise.
        let out: Vec<f64> = li.iter().map(|q| *q as f64 / 32768.0).collect();
        let plain: Vec<f64> = x
            .iter()
            .map(|v| (*v as f64 * 32768.0).round() / 32768.0)
            .collect();
        let fund = tone_power(&out, rate, f0);
        let harm = |y: &[f64]| {
            (2..24)
                .map(|h| tone_power(y, rate, f0 * h as f64))
                .sum::<f64>()
        };
        let (d, r) = (harm(&out), harm(&plain));
        assert!(r > fund * 1e-3, "rounding makes harmonics: {r} {fund}");
        assert!(d < r * 1e-2, "dithered harmonics {d} vs rounded {r}");
        assert!(d < fund * 1e-3, "the harmonics are noise: {d} {fund}");
        // Digital silence stays silence.
        let z = vec![0.0f32; 4096];
        let (zl, zr) = to_16(&z, &z, false);
        assert!(zl.iter().chain(&zr).all(|v| *v == 0));
        // Shaped: the noise below 4 kHz is lower than plain TPDF's.
        let quiet: Vec<f32> = (0..n)
            .map(|i| {
                (0.25 * lsb * (2.0 * std::f64::consts::PI * 437.0 * i as f64 / rate).sin()) as f32
            })
            .collect();
        let low = |v: &[i32]| -> f64 {
            [300.0, 900.0, 1700.0, 2600.0, 3500.0]
                .iter()
                .map(|f| {
                    let e: Vec<f64> = v
                        .iter()
                        .zip(&quiet)
                        .map(|(q, s)| *q as f64 / 32768.0 - *s as f64)
                        .collect();
                    tone_power(&e, rate, *f)
                })
                .sum()
        };
        let flat = low(&to_16(&quiet, &quiet, false).0);
        let shaped = low(&to_16(&quiet, &quiet, true).0);
        assert!(shaped < flat * 0.3, "shaped {shaped} flat {flat}");
        // Full scale is clamped, not wrapped.
        let (big, _) = to_16(&[1.5, -1.5, 0.99999], &[0.0; 3], false);
        assert_eq!(&big[..2], &[32767, -32768]);
    }

    /// WAV 16 and FLAC 16 files read back on the 16-bit grid, within the
    /// dither of the float mix.
    #[test]
    fn wav16_and_flac16_read_back() {
        let d = tmp("w16");
        let p = small_project(&d);
        let f32s = export(
            &p,
            &d,
            &spec(ExportWhat::Mix, ExportFormat::Wav32f),
            &mut |_| {},
        )
        .unwrap();
        let (fl, _, _) = read(&f32s[0]);
        for f in [ExportFormat::Wav16, ExportFormat::Flac16] {
            let got = export(&p, &d, &spec(ExportWhat::Mix, f), &mut |_| {}).unwrap();
            let (l, _, rate) = read(&got[0]);
            assert_eq!(rate, 48000);
            assert_eq!(l.len(), fl.len(), "{f:?}");
            for (a, b) in l.iter().zip(&fl) {
                let q = *a as f64 * 32768.0;
                assert!((q - q.round()).abs() < 1e-6, "{f:?}: off the grid");
                assert!((a - b).abs() <= 2.0 / 32768.0 + 1e-6, "{f:?}: {a} {b}");
            }
            if f == ExportFormat::Wav16 {
                // A real 16-bit file: 2 bytes a sample.
                let bytes = std::fs::read(&got[0]).unwrap();
                assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 16);
                assert_eq!(bytes.len(), 44 + l.len() * 4);
            }
        }
        let _ = std::fs::remove_dir_all(d);
    }

    /// RATE: 48 kHz to 44.1 kHz keeps the length (in time) and the level
    /// of a tone in the band, and lets nothing above 22.05 kHz fold back.
    #[test]
    fn a_sample_rate_conversion_keeps_length_and_level_and_does_not_alias() {
        let d = tmp("src");
        let (mut p, a) = dry_project("Src");
        let n = 96000;
        let lo = media(&d, "lo.wav", n, |i| sine(i, 1000.0, 0.5));
        add(&mut p, a, audio_clip(&lo, 0.0, n as u64, 4800));
        let mut s = spec(ExportWhat::Mix, ExportFormat::Wav32f);
        s.tail = false;
        let base = export(&p, &d, &s, &mut |_| {}).unwrap();
        let (bl, _, _) = read(&base[0]);
        s.rate = Some(44100);
        let got = export(&p, &d, &s, &mut |_| {}).unwrap();
        let (l, r, rate) = read(&got[0]);
        assert_eq!(rate, 44100);
        let want = (bl.len() as f64 * 44100.0 / 48000.0).round() as usize;
        assert_eq!(l.len(), want);
        assert_eq!(r.len(), want);
        // The tone's level in the middle: the same within 0.01 dB.
        let mid = |x: &[f32], rate: f64| {
            let a = (0.5 * rate) as usize;
            rms(&x[a..a + (rate * 0.5) as usize])
        };
        let db = 20.0 * (mid(&l, 44100.0) / mid(&bl, 48000.0)).log10();
        assert!(db.abs() < 0.01, "{db} dB");
        // 23 kHz (over the new Nyquist) is gone: more than 100 dB down,
        // nothing folds back to 21.1 kHz.
        let (mut q, b) = dry_project("Src");
        let hi = media(&d, "hi.wav", n, |i| sine(i, 23000.0, 0.5));
        add(&mut q, b, audio_clip(&hi, 0.0, n as u64, 4800));
        let got = export(&q, &d, &s, &mut |_| {}).unwrap();
        let (l, _, _) = read(&got[0]);
        let left = mid(&l, 44100.0);
        let before = rms(&bl[24000..48000]);
        assert!(
            20.0 * (left / before).log10() < -100.0,
            "{} dB",
            20.0 * (left / before).log10()
        );
        let _ = std::fs::remove_dir_all(d);
    }

    /// TAIL: AUTO rings out until the mix stays under -90 dBFS (the file
    /// ends at its last sample above), OFF cuts at the end, FIXED is that
    /// long exactly, and a sound that never stops is cut at 30 s.
    #[test]
    fn the_tail_is_auto_off_or_fixed() {
        let d = tmp("tail");
        let p = small_project(&d);
        let frames = 48000;
        let auto = render_on(&p, &d, None, 0, frames, Tail::Auto, &mut |_| {}, 0);
        assert!(auto.0.len() > frames + 4800, "{}", auto.0.len());
        let last = auto.0.len() - 1;
        assert!(auto.0[last].abs() >= TAIL_FLOOR || auto.1[last].abs() >= TAIL_FLOOR);
        let off = render_on(&p, &d, None, 0, frames, Tail::Off, &mut |_| {}, 0);
        assert_eq!(off.0.len(), frames);
        let fixed = render_on(&p, &d, None, 0, frames, Tail::Secs(3.0), &mut |_| {}, 0);
        assert_eq!(fixed.0.len(), frames + 3 * 48000);
        // The fixed tail is the same sound as AUTO's, as far as both go.
        let k = auto.0.len().min(fixed.0.len());
        assert!(auto.0[..k] == fixed.0[..k]);
        // The spec's tail: OFF, AUTO, FIXED.
        let mut s = spec(ExportWhat::Mix, ExportFormat::Wav24);
        assert_eq!(tail_of(&s), Tail::Auto);
        s.tail_secs = Some(5.0);
        assert_eq!(tail_of(&s), Tail::Secs(5.0));
        s.tail = false;
        assert_eq!(tail_of(&s), Tail::Off);
        // A tone that goes on past the range: AUTO stops at 30 s.
        let (mut q, a) = dry_project("Long");
        let f = media(&d, "long.wav", 48000 * 40, |i| sine(i, 220.0, 0.2));
        add(&mut q, a, audio_clip(&f, 0.0, 48000 * 40, 0));
        let long = render_on(&q, &d, None, 0, 4800, Tail::Auto, &mut |_| {}, 0);
        assert_eq!(long.0.len(), 4800 + 30 * 48000);
        let _ = std::fs::remove_dir_all(d);
    }

    /// A range in the middle (selection, loop, part) rings out without
    /// what comes after it: the next clip is left out, a clip that plays
    /// on over the end fades out over 10 ms after it (no click), and the
    /// range itself sounds exactly as without the tail.
    #[test]
    fn a_range_tail_never_carries_the_next_clips() {
        let d = tmp("cut");
        let (mut p, a) = dry_project("Cut");
        // A pad (220 Hz) from 0 for 4 s, the next clip (1 kHz) at beat 4.
        let pad = media(&d, "pad.wav", 4 * 48000, |i| sine(i, 220.0, 0.3));
        let next = media(&d, "next.wav", 48000, |i| sine(i, 1000.0, 0.5));
        add(&mut p, a, audio_clip(&pad, 0.0, 4 * 48000, 0));
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: "B".into(),
                plugin: None,
                index: None,
            },
        );
        let b = id_of(&p, "B");
        add(&mut p, b, audio_clip(&next, 4.0, 48000, 0));
        // The selection 1 s .. 2 s (beats 2 .. 4), tail AUTO.
        let mut s = spec(ExportWhat::Region, ExportFormat::Wav32f);
        s.range = Some((2.0, 4.0));
        let with = export(&p, &d, &s, &mut |_| {}).unwrap();
        let (l, _, _) = read(&with[0]);
        s.tail = false;
        let without = export(&p, &d, &s, &mut |_| {}).unwrap();
        let (l0, _, _) = read(&without[0]);
        assert_eq!(l0.len(), 48000);
        assert!(l[..48000] == l0[..], "the range sounds as without the tail");
        // The pad fades out over 10 ms after the end, then silence: no
        // next clip in the tail.
        let fade = (CUT_FADE_SECS * 48000.0) as usize;
        assert!(l.len() <= 48000 + fade + 1, "{}", l.len());
        // No click: no jump larger than the pad's own steepest step.
        let steep = 0.3 * 220.0 * std::f32::consts::TAU / 48000.0 * 1.05;
        let worst = l
            .windows(2)
            .skip(48000 - 64)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(worst <= steep, "{worst} > {steep}");
        // The cut ends at zero (no DC step at the file's end).
        assert!(l.last().unwrap().abs() < 0.01, "{}", l.last().unwrap());
        // Before 1.11.0 the tail carried the next clip: render the
        // project as it is for the same time to see it there.
        let old = render_on(&p, &d, None, 48000, 48000, Tail::Secs(0.5), &mut |_| {}, 0);
        assert!(rms(&old.0[48000..]) > 0.1, "the next clip would play there");
        // A MIDI clip over the end is cut at the end (its notes too).
        let q = small_project(&d);
        let tm = TempoMap::new(&q.time, q.sample_rate);
        let c = cut_after(&q, 0.75, &tm);
        let synth = id_of(&c, "SYNTH");
        let mc = &c.track(synth).unwrap().clips[0];
        let ClipData::Midi { len, takes, .. } = &mc.data else {
            panic!("midi")
        };
        assert!((len - 0.75).abs() < 1e-9);
        assert_eq!(takes[0].notes.len(), 1);
        assert!((takes[0].notes[0].1 - 0.5).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(d);
    }

    /// LEVEL SONGS: every song reaches the target within 0.2 LU (the
    /// final true-peak limiter where gain alone would go over), the true
    /// peak stays at the ceiling, and the tail keeps its length.
    #[test]
    fn level_songs_reaches_the_target_under_the_ceiling() {
        let d = tmp("level");
        let (mut p, a) = dry_project("Level");
        let loud = media(&d, "loud.wav", 4 * 48000, |i| drums(i, 0.5));
        let soft = media(&d, "soft.wav", 4 * 48000, |i| drums(i, 0.2));
        add(&mut p, a, audio_clip(&loud, 0.0, 4 * 48000, 480));
        add(&mut p, a, audio_clip(&soft, 16.0, 4 * 48000, 480));
        op(
            &mut p,
            Op::SetSongs {
                songs: vec![
                    Song {
                        name: "Loud".into(),
                        start: 0.0,
                        end: 8.0,
                        ..Default::default()
                    },
                    Song {
                        name: "Soft".into(),
                        start: 16.0,
                        end: 24.0,
                        ..Default::default()
                    },
                ],
            },
        );
        let mut s = spec(ExportWhat::Album, ExportFormat::Wav32f);
        let plain = export_report(&p, &d, &s, &mut |_| {}).unwrap();
        let check = plain.check.clone().unwrap();
        assert_eq!(check.files.len(), 2);
        assert!(
            check.warnings.iter().any(|w| w.contains("differ")),
            "{check:?}"
        );
        for target in [-14.0f32, -9.0] {
            s.normalize = Some(target);
            s.level = true;
            let r = export_report(&p, &d, &s, &mut |_| {}).unwrap();
            for (k, f) in r.files.iter().enumerate() {
                let (l, rr, _) = read(f);
                let lufs = loudness(&l, &rr, 48000);
                assert!(
                    (lufs - target).abs() < 0.2,
                    "{target}: {} {lufs}",
                    f.display()
                );
                let tp = nirumasterlab_core::truepeak::true_peak_db(&l, &rr);
                assert!(tp <= -1.0 + 0.05, "{target}: {} {tp} dBTP", f.display());
                // The same length as the song as mixed: the tail stays.
                assert_eq!(l.len(), read(&plain.files[k]).0.len());
            }
            let c = r.check.unwrap();
            assert!(c.warnings.is_empty(), "{c:?}");
            // Loud targets need the limiter on the drums.
            assert!(c.files.iter().any(|f| f.limited_db > 0.5), "{c:?}");
        }
        // AS MIXED: the songs meet at their average loudness.
        s.normalize = None;
        let r = export_report(&p, &d, &s, &mut |_| {}).unwrap();
        let l: Vec<f32> = r
            .files
            .iter()
            .map(|f| {
                let (l, rr, _) = read(f);
                loudness(&l, &rr, 48000)
            })
            .collect();
        assert!((l[0] - l[1]).abs() < 0.3, "{l:?}");
        // Gain alone (LEVEL off) stops at the ceiling: quieter.
        s.level = false;
        s.normalize = Some(-9.0);
        let r = export_report(&p, &d, &s, &mut |_| {}).unwrap();
        let (l, rr, _) = read(&r.files[0]);
        assert!(loudness(&l, &rr, 48000) < -9.5);
        assert!(r.normalized.unwrap().true_peak <= -1.0 + 0.02);
        let _ = std::fs::remove_dir_all(d);
    }

    /// The final limiter holds a ceiling on hot material (a true peak
    /// between the samples included) and keeps the length and timing.
    #[test]
    fn the_final_limiter_holds_the_true_peak_ceiling() {
        let n = 48000 * 3;
        // Inter-sample peaks: a sine at fs/4 with a 45 degree phase.
        let mut l: Vec<f32> = (0..n)
            .map(|i| {
                1.4 * ((i as f32 + 0.5) * std::f32::consts::FRAC_PI_2).sin()
                    * drums(i, 1.0).abs().min(1.0)
            })
            .collect();
        let mut r = l.clone();
        for ceiling in [-1.0f32, -0.3, -2.0] {
            let (mut a, mut b) = (l.clone(), r.clone());
            let gr = limit(&mut a, &mut b, 48000, ceiling);
            assert!(gr > 1.0);
            assert_eq!(a.len(), n);
            let tp = nirumasterlab_core::truepeak::true_peak_db(&a, &b);
            assert!(tp <= ceiling + 0.05, "{ceiling}: {tp}");
        }
        // Quiet material passes untouched in time (the look-ahead is
        // taken out).
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x *= 0.01;
        }
        let (mut a, mut b) = (l.clone(), r.clone());
        limit(&mut a, &mut b, 48000, -1.0);
        let err = a
            .iter()
            .zip(&l)
            .chain(b.iter().zip(&r))
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-6, "{err}");
    }

    /// SONGS and PARTS: the ones picked, one file each, named and in
    /// their folders; a song alone keeps its number.
    #[test]
    fn songs_and_parts_one_file_each() {
        let d = tmp("pick");
        let mut p = small_project(&d);
        let tone = id_of(&p, "TONE");
        let mut c = (*p.track(tone).unwrap().clips[0]).clone();
        c.id = 0;
        c.start = 8.0;
        add(&mut p, tone, c);
        op(
            &mut p,
            Op::SetSongs {
                songs: vec![
                    Song {
                        name: "First".into(),
                        start: 0.0,
                        end: 2.0,
                        ..Default::default()
                    },
                    Song {
                        name: "Second".into(),
                        start: 8.0,
                        end: 10.0,
                        ..Default::default()
                    },
                ],
            },
        );
        op(
            &mut p,
            Op::SetParts {
                parts: vec![
                    Part {
                        id: 0,
                        name: "Intro".into(),
                        start: 0.0,
                        end: 1.0,
                        hold: false,
                        change: Default::default(),
                        fade_ms: 0,
                        color: 0,
                    },
                    Part {
                        id: 0,
                        name: "Verse".into(),
                        start: 1.0,
                        end: 2.0,
                        hold: false,
                        change: Default::default(),
                        fade_ms: 0,
                        color: 0,
                    },
                ],
            },
        );
        let mut s = spec(ExportWhat::Mix, ExportFormat::Wav32f);
        s.songs = vec![1];
        let f = export(&p, &d, &s, &mut |_| {}).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].file_name().unwrap(), "02 Second.wav");
        let mut s = spec(ExportWhat::Mix, ExportFormat::Wav32f);
        s.parts = vec![0, 1];
        s.tail = false;
        let f = export(&p, &d, &s, &mut |_| {}).unwrap();
        let names: Vec<_> = f
            .iter()
            .map(|x| x.file_name().unwrap().to_owned())
            .collect();
        assert_eq!(names, vec!["01 Intro.wav", "02 Verse.wav"]);
        assert!(f[0]
            .parent()
            .unwrap()
            .to_string_lossy()
            .contains("Small_test_1-parts-"));
        assert_eq!(read(&f[1]).0.len(), 24000);
        // Stems of the songs: a folder per song.
        let mut s = spec(ExportWhat::Stems, ExportFormat::Wav24);
        s.songs = vec![0, 1];
        let f = export(&p, &d, &s, &mut |_| {}).unwrap();
        assert_eq!(f.len(), 6);
        assert_eq!(f[0].parent().unwrap().file_name().unwrap(), "01 First");
        assert_eq!(f[5].parent().unwrap().file_name().unwrap(), "02 Second");
        s.parts = vec![5];
        s.songs.clear();
        assert!(export(&p, &d, &s, &mut |_| {}).is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    /// QUICK MASTER bundles: STREAMING is 16-bit 44.1 kHz at -14 LUFS
    /// under -1 dBTP, CD 16-bit 44.1 kHz with gaps, BANDCAMP and DEMO
    /// add MP3s (when the system has LAME).
    #[test]
    fn bundles_write_a_folder_of_files() {
        let d = tmp("bundle");
        let (mut p, a) = dry_project("Bundle Test");
        let x = media(&d, "x.wav", 4 * 48000, |i| drums(i, 0.3));
        add(&mut p, a, audio_clip(&x, 0.0, 4 * 48000, 480));
        add(&mut p, a, audio_clip(&x, 16.0, 4 * 48000, 480));
        op(
            &mut p,
            Op::SetSongs {
                songs: vec![
                    Song {
                        name: "A".into(),
                        start: 0.0,
                        end: 8.0,
                        ..Default::default()
                    },
                    Song {
                        name: "B".into(),
                        start: 16.0,
                        end: 24.0,
                        ..Default::default()
                    },
                ],
            },
        );
        let mut s = spec(ExportWhat::Album, ExportFormat::Wav24);
        s.bundle = Some(Bundle::Streaming);
        let r = export_report(&p, &d, &s, &mut |_| {}).unwrap();
        assert_eq!(r.files.len(), 2);
        assert!(r.files[0]
            .parent()
            .unwrap()
            .to_string_lossy()
            .contains("Bundle_Test-streaming-"));
        for f in &r.files {
            let bytes = std::fs::read(f).unwrap();
            assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 16);
            let (l, rr, rate) = read(f);
            assert_eq!(rate, 44100);
            let lufs = loudness(&l, &rr, 44100);
            assert!((lufs + 14.0).abs() < 0.2, "{lufs}");
            assert!(nirumasterlab_core::truepeak::true_peak_db(&l, &rr) <= -1.0 + 0.05);
        }
        assert!(r.check.unwrap().written);
        // CD: 2 s gaps between the songs (none set).
        s.bundle = Some(Bundle::Cd);
        let r = export_report(&p, &d, &s, &mut |_| {}).unwrap();
        let a0 = read(&r.files[0]).0;
        let b0 = read(&r.files[1]).0;
        assert!(
            a0.len() >= b0.len() + 2 * 44100 - 2,
            "{} {}",
            a0.len(),
            b0.len()
        );
        // Silence after the dither's hold (16384 samples of zero).
        assert!(a0[a0.len() - 44100..].iter().all(|v| *v == 0.0));
        // One file of the whole project: named after it.
        let mut one = spec(ExportWhat::Mix, ExportFormat::Wav24);
        one.bundle = Some(Bundle::Streaming);
        let r = export_report(&p, &d, &one, &mut |_| {}).unwrap();
        assert_eq!(r.files[0].file_name().unwrap(), "Bundle Test.wav");
        // BANDCAMP and DEMO: WAV 24 (or FLAC 24) and MP3 320.
        s.bundle = Some(Bundle::Bandcamp);
        s.format = ExportFormat::Flac24;
        match export_report(&p, &d, &s, &mut |_| {}) {
            Ok(r) => {
                assert!(crate::mp3::available());
                let names: Vec<String> = r
                    .files
                    .iter()
                    .map(|f| {
                        format!(
                            "{}/{}",
                            f.parent().unwrap().file_name().unwrap().to_string_lossy(),
                            f.file_name().unwrap().to_string_lossy()
                        )
                    })
                    .collect();
                assert_eq!(
                    names,
                    vec![
                        "FLAC/01 A.flac",
                        "MP3/01 A.mp3",
                        "FLAC/02 B.flac",
                        "MP3/02 B.mp3"
                    ]
                );
                assert_eq!(read(&r.files[0]).2, 48000);
            }
            Err(e) => assert!(!crate::mp3::available(), "{e}"),
        }
        s.bundle = Some(Bundle::Demo);
        match export(&p, &d, &s, &mut |_| {}) {
            Ok(f) => assert!(f.iter().all(|f| f.extension().unwrap() == "mp3")),
            Err(e) => assert_eq!(e, crate::mp3::MISSING_HINT),
        }
        // Stems are not bundled.
        let mut st = spec(ExportWhat::Stems, ExportFormat::Wav24);
        st.bundle = Some(Bundle::Cd);
        assert!(export(&p, &d, &st, &mut |_| {}).is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    /// RELEASE CHECK before export writes nothing and measures what the
    /// export then writes; its warnings say what is wrong in plain words.
    #[test]
    fn the_release_check_before_matches_after() {
        let d = tmp("check");
        let p = small_project(&d);
        let mut s = spec(ExportWhat::Mix, ExportFormat::Wav24);
        s.normalize = Some(-16.0);
        s.dir = Some(d.join("out"));
        let before = check_only(&p, &d, &s, &mut |_| {}).unwrap();
        assert!(!before.written && before.paths.is_empty());
        assert!(!d.join("out").exists(), "nothing written");
        let after = export_report(&p, &d, &s, &mut |_| {})
            .unwrap()
            .check
            .unwrap();
        assert!(after.written);
        assert_eq!(after.paths.len(), 1);
        assert_eq!(before.files.len(), 1);
        let (b, a) = (&before.files[0], &after.files[0]);
        assert_eq!((b.lufs, b.true_peak, b.lra), (a.lufs, a.true_peak, a.lra));
        assert!((a.lufs + 16.0).abs() < 0.5, "{a:?}");
        assert!(a.plr > 0.0 && a.seconds > 1.0);
        // Read back: the check agrees with the file.
        let (l, r, _) = read(&after.paths[0]);
        assert!((loudness(&l, &r, 48000) - a.lufs).abs() < 0.2);
        // Stems are not checked.
        let st = spec(ExportWhat::Stems, ExportFormat::Wav24);
        assert!(check_only(&p, &d, &st, &mut |_| {}).is_err());
        // The warnings.
        let hot = FileCheck {
            name: "hot.wav".into(),
            lufs: -6.0,
            true_peak: 0.4,
            plr: 6.4,
            clipped: 12,
            limited_db: 8.0,
            ..Default::default()
        };
        let w = file_warnings(&hot);
        let hot = FileCheck {
            warnings: w.clone(),
            ..hot
        };
        assert_eq!(w.len(), 5, "{w:?}");
        assert!(w[0].contains("12 samples"));
        assert!(w[1].contains("over -1 dBTP"));
        assert!(w[2].contains("turned down 8.0 dB"));
        let fine = FileCheck {
            lufs: -14.0,
            true_peak: -1.2,
            plr: 12.8,
            ..Default::default()
        };
        assert!(file_warnings(&fine).is_empty());
        let g = group_warnings(&[fine.clone(), hot.clone()], false);
        assert!(g[0].contains("differ by 8.0 LU") && g[0].contains("LEVEL SONGS"));
        assert!(group_warnings(&[fine.clone(), fine], false).is_empty());
        let rep = Report {
            files: vec![d.join("a.wav")],
            check: Some(ReleaseCheck {
                files: vec![hot],
                ..Default::default()
            }),
            ..Report::default()
        };
        assert!(rep
            .message()
            .ends_with("RELEASE CHECK: 5 warnings (Ctrl+E)"));
        assert!(check_text(&before).contains("LUFS"));
        let _ = std::fs::remove_dir_all(d);
    }

    /// `nirudaw export` flags.
    #[test]
    fn the_command_line_flags() {
        let d = tmp("cli");
        let mut p = small_project(&d);
        op(
            &mut p,
            Op::SetSongs {
                songs: vec![
                    Song {
                        name: "A".into(),
                        start: 0.0,
                        end: 1.0,
                        ..Default::default()
                    },
                    Song {
                        name: "B".into(),
                        start: 1.0,
                        end: 2.0,
                        ..Default::default()
                    },
                ],
            },
        );
        let a = |s: &str| -> Vec<String> { s.split_whitespace().map(String::from).collect() };
        let s = spec_from_args(&a("DIR"), &p).unwrap();
        assert_eq!(s, ExportSpec::default());
        let s = spec_from_args(
            &a("DIR --wav16 --shaped --rate 44.1 --tail 4 --level-songs --normalize -14 --ceiling -0.5"),
            &p,
        )
        .unwrap();
        assert_eq!(s.format, ExportFormat::Wav16);
        assert!(s.shaped && s.level);
        assert_eq!(s.rate, Some(44100));
        assert_eq!(s.tail_secs, Some(4.0));
        assert_eq!(s.normalize, Some(-14.0));
        assert_eq!(s.ceiling, Some(-0.5));
        let s = spec_from_args(&a("DIR --songs 2"), &p).unwrap();
        assert_eq!((s.what, s.songs.clone()), (ExportWhat::Album, vec![1]));
        let s = spec_from_args(&a("DIR --range songs --stems"), &p).unwrap();
        assert_eq!((s.what, s.songs), (ExportWhat::Stems, vec![0, 1]));
        let s = spec_from_args(&a("DIR --range 4:8 --tail off --flac16"), &p).unwrap();
        assert_eq!(s.what, ExportWhat::Region);
        assert_eq!(s.range, Some((4.0, 8.0)));
        assert!(!s.tail);
        assert_eq!(s.format, ExportFormat::Flac16);
        let s = spec_from_args(&a("DIR --bundle Streaming --album"), &p).unwrap();
        assert_eq!(s.bundle, Some(Bundle::Streaming));
        assert_eq!(s.what, ExportWhat::Album);
        for bad in [
            "DIR --songs 3",
            "DIR --parts 1",
            "DIR --range 8:4",
            "DIR --rate 22050",
            "DIR --bundle tape",
            "DIR --tail soon",
            "DIR --normalize",
        ] {
            assert!(spec_from_args(&a(bad), &p).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    /// 1.17 mix: --versions all renders each stored mix version as its
    /// own file, named after it, with that version's faders.
    #[test]
    fn every_mix_version_is_its_own_file() {
        let d = tmp("versions");
        let mut p = small_project(&d);
        let tone = id_of(&p, "TONE");
        let store = |p: &mut Project, slot: u8, name: &str| {
            let o = crate::mixversions::store_op(p, slot, Some(name), None);
            op(p, o);
        };
        store(&mut p, 0, "FULL");
        for id in [tone, id_of(&p, "SYNTH")] {
            op(
                &mut p,
                Op::SetTrack {
                    id,
                    field: crate::ops::TrackField::Volume(-60.0),
                },
            );
        }
        store(&mut p, 1, "NO TONE");
        let a = |s: &str| -> Vec<String> { s.split(' ').map(String::from).collect() };
        let spec = spec_from_args(&a("DIR --versions all"), &p).unwrap();
        assert_eq!(spec.versions, vec![0, 1]);
        assert!(spec_from_args(&a("DIR --versions c"), &p).is_err());
        let rep = export_report(&p, &d, &spec, &mut |_| {}).unwrap();
        assert_eq!(rep.files.len(), 2, "{:?}", rep.files);
        let names: Vec<String> = rep
            .files
            .iter()
            .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert!(
            names[0].contains("A_FULL") || names[0].contains("A FULL"),
            "{names:?}"
        );
        assert!(names[1].contains("NO"), "{names:?}");
        let peak = |f: &Path| read(f).0.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(
            peak(&rep.files[0]) > 4.0 * peak(&rep.files[1]),
            "version A has the tone and the synth up"
        );
        let _ = std::fs::remove_dir_all(d);
    }
}

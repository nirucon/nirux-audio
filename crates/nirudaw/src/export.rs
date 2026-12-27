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
use crate::ipc::{ExportFormat, ExportSpec, ExportWhat, TrackJob, TrackRange, TrackSound};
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
        match self.one_thread {
            Some(name) => format!("{line} (one thread: {name} loads in the background)"),
            None => line,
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
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let (a, b) = match (spec.what, spec.range) {
        (_, Some(r)) => r,
        (ExportWhat::Region, None) => (p.looping.start, p.looping.end),
        _ => (0.0, p.end_beat(&tm)),
    };
    let (a, b) = (a.min(b).max(0.0), a.max(b).max(0.0));
    let from = tm.beat_to_sample(a).round() as i64;
    let frames = (tm.beat_to_sample(b).round() as i64 - from).max(0) as usize;
    if frames == 0 && !spec.tail {
        return Err("Nothing to export: the range is empty".into());
    }
    let out = spec.dir.clone().unwrap_or_else(|| dir.join("export"));
    let base = safe_name(&p.name);
    let stamp = stamp();
    let ext = match spec.format {
        ExportFormat::Flac24 => "flac",
        ExportFormat::Mp3Cbr320 | ExportFormat::Mp3V0 => "mp3",
        _ => "wav",
    };
    if spec.format.is_mp3() && !crate::mp3::available() {
        return Err(crate::mp3::MISSING_HINT.into());
    }
    let artist = spec.artist.clone().unwrap_or_default();
    let tags = |title: String| crate::mp3::Tags {
        title,
        artist: artist.clone(),
        ..Default::default()
    };
    let mix_copy = offline_copy(p);
    let mut report = Report {
        one_thread: one_thread_note(p),
        ..Report::default()
    };
    match spec.what {
        ExportWhat::Mix | ExportWhat::Region => {
            let (mut l, mut r) = render(&mix_copy, dir, None, from, frames, spec.tail, &mut |f| {
                progress(f * 0.95)
            });
            if let Some(target) = spec.normalize {
                let (g, n) = normalize_gain(&l, &r, p.sample_rate, target);
                apply_gain(&mut l, &mut r, g);
                report.normalized = Some(finish_norm(n, g, &[(&l, &r)], p.sample_rate));
            }
            std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
            let kind = if spec.what == ExportWhat::Region {
                "-region"
            } else {
                ""
            };
            let path = out.join(format!("{base}{kind}-{stamp}.{ext}"));
            write_file(
                &path,
                spec.format,
                p.sample_rate,
                &l,
                &r,
                &tags(p.name.clone()),
            )?;
            report.seconds = l.len() as f64 / p.sample_rate as f64;
            report.files.push(path);
        }
        ExportWhat::Stems => {
            let stem_dir = out.join(format!("{base}-stems-{stamp}"));
            let mut stems = stem_list(p);
            if let Some(o) = only {
                stems.retain(|(id, _)| o.contains(id));
            }
            if stems.is_empty() {
                return Err("Nothing to export: no tracks".into());
            }
            let total = stems.len() + usize::from(spec.normalize.is_some());
            let mut gain = 1.0f32;
            let mut norm = None;
            if let Some(target) = spec.normalize {
                let (l, r) = render(&mix_copy, dir, None, from, frames, spec.tail, &mut |f| {
                    progress(f / total as f32 * 0.95)
                });
                let (g, n) = normalize_gain(&l, &r, p.sample_rate, target);
                gain = g;
                norm = Some((n, l, r));
            }
            let mut rendered: Vec<(String, String, Vec<f32>, Vec<f32>)> = Vec::new();
            for (k, (id, name)) in stems.iter().enumerate() {
                let done = k + usize::from(spec.normalize.is_some());
                let (copy, only) = stem_copy(p, *id);
                let (l, r) = render(&copy, dir, only, from, frames, spec.tail, &mut |f| {
                    progress((done as f32 + f) / total as f32 * 0.95)
                });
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
                let room = db_to_lin(NORMALIZE_PEAK_DB - peak);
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
                let mut res = finish_norm(n, g, &all, p.sample_rate);
                res.after = loudness(&ml, &mr, p.sample_rate);
                report.normalized = Some(res);
            }
            std::fs::create_dir_all(&stem_dir)
                .map_err(|e| format!("{}: {e}", stem_dir.display()))?;
            for (name, stem, l, r) in &rendered {
                let path = stem_dir.join(name);
                let t = tags(format!("{}: {stem}", p.name));
                write_file(&path, spec.format, p.sample_rate, l, r, &t)?;
                if report.files.is_empty() {
                    report.seconds = l.len() as f64 / p.sample_rate as f64;
                }
                report.files.push(path);
            }
        }
        ExportWhat::Album => album(p, dir, spec, &out, ext, &mut report, progress)?,
    }
    progress(1.0);
    Ok(report)
}

/// EXPORT ALBUM: every song of the project (`model::Song`) as its own
/// file in `<out>/<Project>-album-<stamp>/`, "01 Song.ext", the song's
/// range with its own tail (the next song's clips are left out of the
/// render, `songs::alone`), each normalized to the target on its own,
/// MP3s tagged with the album (the project), title and track number, and
/// `spec.gap` seconds of silence after each song but the last.
fn album(
    p: &Project,
    dir: &Path,
    spec: &ExportSpec,
    out: &Path,
    ext: &str,
    report: &mut Report,
    progress: &mut dyn FnMut(f32),
) -> Result<(), String> {
    let songs = crate::songs::album(p);
    if songs.is_empty() {
        return Err("Nothing to export: the project has no songs (the SONGS row in Record)".into());
    }
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let folder = out.join(format!("{}-album-{}", safe_name(&p.name), stamp()));
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let n = songs.len();
    let gap = (spec.gap.clamp(0.0, 30.0) as f64 * p.sample_rate as f64) as usize;
    let mut peak = f32::MIN;
    let mut first_norm: Option<Normalized> = None;
    for (k, (num, stem, a, b)) in songs.iter().enumerate() {
        let from = tm.beat_to_sample(*a).round() as i64;
        let frames = (tm.beat_to_sample(*b).round() as i64 - from).max(0) as usize;
        let copy = offline_copy(&crate::songs::alone(p, *b));
        let (mut l, mut r) = render(&copy, dir, None, from, frames, spec.tail, &mut |f| {
            progress((k as f32 + f) / n as f32 * 0.97)
        });
        if let Some(target) = spec.normalize {
            let (g, nn) = normalize_gain(&l, &r, p.sample_rate, target);
            apply_gain(&mut l, &mut r, g);
            let res = finish_norm(nn, g, &[(&l, &r)], p.sample_rate);
            peak = peak.max(res.true_peak);
            if first_norm.is_none() {
                first_norm = Some(res);
            }
        }
        if k + 1 < n && gap > 0 {
            l.resize(l.len() + gap, 0.0);
            r.resize(r.len() + gap, 0.0);
        }
        let title = p.songs[k].name.clone();
        let tags = crate::mp3::Tags {
            title,
            artist: spec.artist.clone().unwrap_or_default(),
            album: p.name.clone(),
            track: format!("{num}/{n}"),
        };
        let path = folder.join(format!("{stem}.{ext}"));
        write_file(&path, spec.format, p.sample_rate, &l, &r, &tags)?;
        if report.files.is_empty() {
            report.seconds = l.len() as f64 / p.sample_rate as f64;
        }
        report.files.push(path);
    }
    if let Some(mut nn) = first_norm {
        nn.true_peak = peak;
        report.normalized = Some(nn);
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
    let (l, r) = render(&q, dir, None, 0, frames, true, progress);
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
    let ext = match spec.format {
        ExportFormat::Flac24 => "flac",
        ExportFormat::Mp3Cbr320 | ExportFormat::Mp3V0 => "mp3",
        _ => "wav",
    };
    let mut report = Report {
        one_thread: one_thread_note(p),
        ..Report::default()
    };
    let n = job.tracks.len();
    for (k, id) in job.tracks.iter().enumerate() {
        let t = p.track(*id).ok_or("no such track")?;
        let copy = track_copy(p, *id, job.sound, &job.clips);
        let (mut l, mut r) = render(&copy, dir, None, from, frames, spec.tail, &mut |f| {
            progress((k as f32 + f) / n as f32 * 0.95)
        });
        if let Some(target) = spec.normalize {
            let (g, nn) = normalize_gain(&l, &r, p.sample_rate, target);
            apply_gain(&mut l, &mut r, g);
            report.normalized = Some(finish_norm(nn, g, &[(&l, &r)], p.sample_rate));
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
        write_file(
            &path,
            spec.format,
            p.sample_rate,
            &l,
            &r,
            &crate::mp3::Tags {
                title,
                artist,
                ..Default::default()
            },
        )?;
        if report.files.is_empty() {
            report.seconds = l.len() as f64 / p.sample_rate as f64;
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
    let (l, r) = render(&q, dir, None, from, frames, true, progress);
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
    render(&copy, dir, only, from, frames, false, &mut |_| {})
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
    tail: bool,
    progress: &mut dyn FnMut(f32),
) -> (Vec<f32>, Vec<f32>) {
    // 1.9.0 hw: through the hardware in real time when a hardware insert
    // plays in this render.
    let live = LIVE.with(|l| l.borrow_mut().take());
    if let Some(mut lr) = live {
        let out = if lr.wants(p) {
            Some(lr.render(p, only, from, frames, tail, progress))
        } else {
            None
        };
        LIVE.with(|l| *l.borrow_mut() = Some(lr));
        match out {
            Some(Some(x)) => return x,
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
    tail: bool,
    progress: &mut dyn FnMut(f32),
    workers: usize,
) -> (Vec<f32>, Vec<f32>) {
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
        let max_tail = if tail {
            (TAIL_MAX_SECS * rate as f64) as usize
        } else {
            0
        };
        let main = frames + lat;
        let mut l: Vec<f32> = Vec::with_capacity(main + if tail { rate as usize * 2 } else { 0 });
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
            } else if tail && at < main + max_tail && quiet < rate as usize {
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
    if tail {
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
/// going above -1 dBTP, and the loudness before.
fn normalize_gain(l: &[f32], r: &[f32], rate: u32, target: f32) -> (f32, (f32, f32)) {
    let before = loudness(l, r, rate);
    if before <= -100.0 {
        return (1.0, (target, before));
    }
    let want = target - before;
    let peak = true_peak_db(l, r);
    let gain = want.min(NORMALIZE_PEAK_DB - peak);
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
    use std::io::Write;
    let n = l.len().min(r.len());
    let bytes = (bits / 8) as usize;
    let data_len = n * 2 * bytes;
    if data_len as u64 + 36 > u32::MAX as u64 {
        return Err("too long for a WAV file (4 GB); use FLAC".into());
    }
    let mut out = Vec::with_capacity(44 + data_len);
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
    let tmp = path.with_extension("part");
    let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    f.write_all(&out).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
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
            range: None,
            normalize: None,
            tail: true,
            dir: None,
            artist: None,
            gap: 0.0,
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
}

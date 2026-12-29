//! 1.11.0 quant2: what QUANTIZE AUDIO moves a hit toward, and how much.
//!
//! 1.10 moved every hit toward the grid. A player who follows the band
//! rather than the click sits a steady 20 to 40 ms off the grid for a
//! whole song, so the grid would pull the whole song away from the band.
//! Here:
//!
//! - **REFERENCE.** GRID (as 1.10), LOCAL GROOVE (the grid line shifted by
//!   the typical timing of the hits around it: the median of the hits'
//!   offsets over GROOVE OVER bars, so hits are pulled toward the pulse
//!   that is actually played, and an outlier does not move it), or TRACK
//!   (the hits of another track: the band, a kick; only hits that have
//!   one within the WINDOW move).
//! - **ONLY OFF BY.** A dead zone: a hit closer to its target than this
//!   does not move at all (its sound stays sample for sample); a hit
//!   further off moves by STRENGTH.
//! - **FLAM GUARD.** A hit within this many ms after the one before is
//!   part of it (a flam, a drag, a grace note): the group moves as one,
//!   timed by its loudest hit (the main stroke), so its spacing stays.
//! - **PRESETS.** One click for a good start, and the user's own.
//!
//! With REFERENCE GRID, ONLY OFF BY 0 and no hits closer together than
//! FLAM GUARD, the moves are exactly 1.10's (`groove::moves`), so the
//! render is too. The same functions make the GUI's APPLY, the timing
//! check in Edit and the `nirudaw quantize` and `nirudaw timing`
//! commands, so they agree to the sample.
use crate::groove::{grid_line, Quant};
use crate::model::{Clip, ClipData, Project};
use crate::tempo::TempoMap;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What a hit moves toward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reference {
    #[default]
    Grid,
    Local,
    Track,
}

/// REFERENCE's names (`Reference::of`).
pub const REFERENCES: [&str; 3] = ["GRID", "LOCAL GROOVE", "TRACK"];

impl Reference {
    pub fn of(i: usize) -> Reference {
        match i {
            1 => Reference::Local,
            2 => Reference::Track,
            _ => Reference::Grid,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Reference::Grid => 0,
            Reference::Local => 1,
            Reference::Track => 2,
        }
    }

    /// From a command line word: grid, local, track.
    pub fn parse(s: &str) -> Option<Reference> {
        match s.to_ascii_lowercase().as_str() {
            "grid" => Some(Reference::Grid),
            "local" | "groove" | "local-groove" => Some(Reference::Local),
            "track" => Some(Reference::Track),
            _ => None,
        }
    }
}

/// GROOVE OVER's default (bars).
pub const GROOVE_BARS: f64 = 8.0;
/// FLAM GUARD's default (ms).
pub const FLAM_MS: f64 = 45.0;
/// A reference track is read this much (seconds) beyond the range.
const REF_PAD_S: f64 = 0.5;

/// The settings 1.11 adds to `groove::Quant`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opts {
    pub reference: Reference,
    /// ONLY OFF BY (ms; 0: every hit moves, as 1.10).
    pub dead_ms: f64,
    /// GROOVE OVER (bars) for LOCAL GROOVE.
    pub bars: f64,
    /// FLAM GUARD (ms; 0: off).
    pub flam_ms: f64,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            reference: Reference::Grid,
            dead_ms: 0.0,
            bars: GROOVE_BARS,
            flam_ms: FLAM_MS,
        }
    }
}

/// The bar position of `beat`: bar number plus how far into it (0..1).
fn bar_pos(tm: &TempoMap, beat: f64) -> f64 {
    let (bar, c, f) = tm.bar_of(beat);
    let num = tm.meter_at(beat).0.max(1) as f64;
    bar as f64 + (c as f64 + f) / num
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n == 0 {
        0.0
    } else if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    }
}

/// Where each hit goes before STRENGTH and the dead zone: its target
/// (a sample of the project) and the move to it (samples), None where it
/// has no target in the WINDOW. `attacks` are frames of a clip starting
/// at sample `s0`, `refs` the reference track's hits (samples, in order)
/// for TRACK.
pub fn targets(
    attacks: &[u64],
    s0: f64,
    tm: &TempoMap,
    q: &Quant,
    o: &Opts,
    refs: &[f64],
) -> Vec<Option<(f64, f64)>> {
    let win = q.window.clamp(0.0, 1.0);
    let half_at = |beat: f64| tm.samples_per_beat(beat) * q.grid * 0.5;
    let at: Vec<f64> = attacks.iter().map(|a| s0 + *a as f64).collect();
    let beats: Vec<f64> = at.iter().map(|s| tm.sample_to_beat(*s)).collect();
    let lines: Vec<f64> = beats
        .iter()
        .map(|b| tm.beat_to_sample(grid_line(*b, q)))
        .collect();
    // LOCAL GROOVE: the median offset of the hits within GROOVE OVER
    // bars around each one.
    let local: Vec<f64> = if o.reference == Reference::Local {
        let pos: Vec<f64> = beats.iter().map(|b| bar_pos(tm, *b)).collect();
        let offs: Vec<f64> = at.iter().zip(&lines).map(|(a, l)| a - l).collect();
        let h = (o.bars.max(0.0)) / 2.0;
        let (mut lo, mut hi) = (0usize, 0usize);
        (0..at.len())
            .map(|i| {
                while lo < i && pos[lo] < pos[i] - h - 1e-9 {
                    lo += 1;
                }
                if hi < i {
                    hi = i;
                }
                while hi + 1 < at.len() && pos[hi + 1] <= pos[i] + h + 1e-9 {
                    hi += 1;
                }
                let mut w: Vec<f64> = offs[lo..=hi].to_vec();
                median(&mut w)
            })
            .collect()
    } else {
        Vec::new()
    };
    (0..at.len())
        .map(|i| {
            let target = match o.reference {
                Reference::Grid => lines[i],
                Reference::Local => lines[i] + local[i],
                Reference::Track => {
                    let k = refs.partition_point(|r| *r < at[i]);
                    let near = [k.checked_sub(1), Some(k)]
                        .into_iter()
                        .flatten()
                        .filter_map(|k| refs.get(k).copied())
                        .min_by(|a, b| (a - at[i]).abs().total_cmp(&(b - at[i]).abs()))?;
                    near
                }
            };
            let d = target - at[i];
            if d.abs() > half_at(beats[i]) * win + 0.5 {
                None
            } else {
                Some((target, d))
            }
        })
        .collect()
}

/// The flam groups of `attacks` (frames, in order): for each hit the
/// index of the hit that times its group (the loudest of `levels`), with
/// FLAM GUARD `flam` frames (0: each its own).
pub fn leaders(attacks: &[u64], levels: &[f32], flam: u64) -> Vec<usize> {
    let n = attacks.len();
    let mut out: Vec<usize> = (0..n).collect();
    if flam == 0 {
        return out;
    }
    let mut start = 0;
    for i in 0..=n {
        let ends = i == n || (i > 0 && attacks[i] - attacks[i - 1] > flam);
        if i > 0 && ends {
            let lvl = |k: usize| levels.get(k).copied().unwrap_or(0.0);
            let lead = (start..i).fold(start, |b, k| if lvl(k) > lvl(b) { k } else { b });
            for x in out.iter_mut().take(i).skip(start) {
                *x = lead;
            }
            start = i;
        }
    }
    out
}

/// The peak of `mono` over the 10 ms after each hit (`hits` frames of
/// `mono`): which hit of a flam is the main stroke.
pub fn levels(mono: &[f32], hits: &[u64], rate: u32) -> Vec<f32> {
    let n = ((rate as f64 * 0.010) as usize).max(1);
    hits.iter()
        .map(|h| {
            let a = (*h as usize).min(mono.len());
            mono[a..(a + n).min(mono.len())]
                .iter()
                .fold(0.0f32, |m, v| m.max(v.abs()))
        })
        .collect()
}

fn frames_of(ms: f64, rate: f64) -> f64 {
    ms * rate / 1000.0
}

/// Where each attack goes: the move in frames (+ later), as
/// `groove::moves` with REFERENCE, ONLY OFF BY and FLAM GUARD. `levels`
/// the hits' peaks (`levels`).
pub fn moves(
    attacks: &[u64],
    s0: f64,
    tm: &TempoMap,
    q: &Quant,
    o: &Opts,
    refs: &[f64],
    levels: &[f32],
) -> Vec<i64> {
    let t = targets(attacks, s0, tm, q, o, refs);
    let dead = frames_of(o.dead_ms.max(0.0), tm.rate);
    let own: Vec<i64> = t
        .iter()
        .map(|x| match x {
            None => 0,
            Some((_, d)) if o.dead_ms > 0.0 && d.abs() <= dead => 0,
            Some((_, d)) => (d * q.strength.clamp(0.0, 1.0)).round() as i64,
        })
        .collect();
    let flam = frames_of(o.flam_ms.max(0.0), tm.rate).round() as u64;
    leaders(attacks, levels, flam)
        .into_iter()
        .map(|l| own[l])
        .collect()
}

/// TIMING CHECK: each hit's distance from its target (ms, signed: +
/// late), the WINDOW left out (every hit has its nearest target) except
/// for TRACK (a hit with no reference hit near is None); the hits of a
/// flam other than its main stroke are None (they are counted with it).
pub fn errors(
    attacks: &[u64],
    s0: f64,
    tm: &TempoMap,
    q: &Quant,
    o: &Opts,
    refs: &[f64],
    levels: &[f32],
) -> Vec<Option<f64>> {
    let mut q1 = *q;
    q1.window = 1.0;
    let t = targets(attacks, s0, tm, &q1, o, refs);
    let flam = frames_of(o.flam_ms.max(0.0), tm.rate).round() as u64;
    let lead = leaders(attacks, levels, flam);
    t.iter()
        .enumerate()
        .map(|(i, x)| {
            if lead[i] != i {
                return None;
            }
            x.map(|(_, d)| -d * 1000.0 / tm.rate)
        })
        .collect()
}

/// How far off a hit is, as the timing colours: 0 under 10 ms, 1 under
/// 20, 2 under 30, 3 from 30 ms.
pub fn grade(ms: f64) -> usize {
    let a = ms.abs();
    if a < 10.0 {
        0
    } else if a < 20.0 {
        1
    } else if a < 30.0 {
        2
    } else {
        3
    }
}

/// The summary of a timing check.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub hits: usize,
    /// |offset| (ms): median and 90th percentile.
    pub p50: f64,
    pub p90: f64,
    /// The share of hits (0..1) more than 20 ms and more than 30 ms off.
    pub over20: f64,
    pub over30: f64,
}

impl Stats {
    pub fn of(errs: impl IntoIterator<Item = f64>) -> Stats {
        let mut a: Vec<f64> = errs.into_iter().map(f64::abs).collect();
        let n = a.len();
        if n == 0 {
            return Stats::default();
        }
        a.sort_by(|x, y| x.total_cmp(y));
        let q = |f: f64| a[((n - 1) as f64 * f).round() as usize];
        Stats {
            hits: n,
            p50: q(0.5),
            p90: q(0.9),
            over20: a.iter().filter(|x| **x > 20.0).count() as f64 / n as f64,
            over30: a.iter().filter(|x| **x > 30.0).count() as f64 / n as f64,
        }
    }

    /// "212 HITS · P50 14 MS · P90 31 MS · 18 % OVER 20 MS · 6 % OVER 30".
    pub fn line(&self) -> String {
        if self.hits == 0 {
            return "NO HITS".into();
        }
        format!(
            "{} HITS · P50 {:.0} MS · P90 {:.0} MS · {:.0} % OVER 20 MS · {:.0} % OVER 30",
            self.hits,
            self.p50,
            self.p90,
            self.over20 * 100.0,
            self.over30 * 100.0
        )
    }
}

/// A part of the project the report has a row for.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub name: String,
    pub start: f64,
    pub end: f64,
}

/// The report's rows over beats `a..b`: the songs there, else the parts,
/// else one row for the range.
pub fn sections(p: &Project, a: f64, b: f64) -> Vec<Section> {
    let over = |s: f64, e: f64| e > a + 1e-9 && s < b - 1e-9;
    let songs: Vec<Section> = p
        .songs
        .iter()
        .filter(|s| over(s.start, s.end))
        .map(|s| Section {
            name: s.name.clone(),
            start: s.start.max(a),
            end: s.end.min(b),
        })
        .collect();
    if !songs.is_empty() {
        return songs;
    }
    let parts: Vec<Section> = p
        .parts
        .iter()
        .filter(|s| over(s.start, s.end))
        .map(|s| Section {
            name: s.name.clone(),
            start: s.start.max(a),
            end: s.end.min(b),
        })
        .collect();
    if !parts.is_empty() {
        return parts;
    }
    vec![Section {
        name: "ALL".into(),
        start: a,
        end: b,
    }]
}

/// The report as a Markdown table.
pub fn table(rows: &[(String, Stats)]) -> String {
    let mut s =
        String::from("| song | hits | p50 | p90 | >20 ms | >30 ms |\n|---|---|---|---|---|---|\n");
    for (name, st) in rows {
        s.push_str(&format!(
            "| {} | {} | {:.1} ms | {:.1} ms | {:.0} % | {:.0} % |\n",
            name,
            st.hits,
            st.p50,
            st.p90,
            st.over20 * 100.0,
            st.over30 * 100.0
        ));
    }
    s
}

// ---------------------------------------------------------------- presets

/// A QUANTIZE AUDIO preset: the settings that say how much to fix (GRID,
/// SOURCE, SENSITIVITY and CROSSFADE stay as they are).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub reference: Reference,
    /// ONLY OFF BY (ms).
    pub dead_ms: f64,
    /// Percent.
    pub strength: f64,
    pub window: f64,
    #[serde(default)]
    pub swing: f64,
    #[serde(default = "flam_default")]
    pub flam_ms: f64,
    #[serde(default = "bars_default")]
    pub bars: f64,
}

fn flam_default() -> f64 {
    FLAM_MS
}

fn bars_default() -> f64 {
    GROOVE_BARS
}

fn preset(
    name: &str,
    reference: Reference,
    dead_ms: f64,
    strength: f64,
    window: f64,
    flam_ms: f64,
) -> Preset {
    Preset {
        name: name.into(),
        reference,
        dead_ms,
        strength,
        window,
        swing: 0.0,
        flam_ms,
        bars: GROOVE_BARS,
    }
}

/// The presets NIRUDAW comes with.
pub fn builtin() -> Vec<Preset> {
    use Reference::*;
    vec![
        preset("FIX THE WORST", Local, 20.0, 75.0, 50.0, FLAM_MS),
        preset("TIGHTEN", Local, 10.0, 60.0, 100.0, FLAM_MS),
        preset("HAND PERCUSSION", Local, 25.0, 70.0, 40.0, 60.0),
        preset("HUMAN", Grid, 0.0, 30.0, 100.0, FLAM_MS),
        preset("ON THE GRID", Grid, 0.0, 100.0, 100.0, FLAM_MS),
    ]
}

/// Where the user's presets are kept.
pub fn presets_path() -> PathBuf {
    crate::devices::config_dir().join("quantize-presets.json")
}

/// The user's own presets (none when there is no file).
pub fn user_presets() -> Vec<Preset> {
    user_presets_in(&presets_path())
}

/// The presets kept in `path`.
pub fn user_presets_in(path: &Path) -> Vec<Preset> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// The built-in presets, then the user's.
pub fn all_presets() -> Vec<Preset> {
    let mut v = builtin();
    v.extend(user_presets());
    v
}

/// The name a preset is saved under: capitals, at most 24 characters.
pub fn clean_name(s: &str) -> String {
    s.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(24)
        .collect::<String>()
        .to_uppercase()
}

/// Keep `p` among the user's presets (one of the same name is replaced;
/// a built-in name is refused).
pub fn save_preset(p: &Preset) -> Result<(), String> {
    save_preset_in(&presets_path(), p)
}

/// `save_preset` into `path`.
pub fn save_preset_in(path: &Path, p: &Preset) -> Result<(), String> {
    let name = clean_name(&p.name);
    if name.is_empty() {
        return Err("a preset needs a name".into());
    }
    if builtin().iter().any(|b| b.name == name) || name == "CUSTOM" {
        return Err(format!(
            "{name} is one of NIRUDAW's own presets: another name"
        ));
    }
    let mut v = user_presets_in(path);
    v.retain(|x| x.name != name);
    v.push(Preset { name, ..p.clone() });
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The preset `p` matches (its index in `list`), if any: a setting
/// changed by hand shows CUSTOM.
pub fn matching(list: &[Preset], p: &Preset) -> Option<usize> {
    let close = |a: f64, b: f64| (a - b).abs() < 0.05;
    list.iter().position(|x| {
        x.reference == p.reference
            && close(x.dead_ms, p.dead_ms)
            && close(x.strength, p.strength)
            && close(x.window, p.window)
            && close(x.swing, p.swing)
            && close(x.flam_ms, p.flam_ms)
            && (p.reference != Reference::Local || close(x.bars, p.bars))
    })
}

// ------------------------------------------------------- the job itself

/// The clips QUANTIZE AUDIO moves together with clip `clip`: it, its
/// edit group's (unless the groups are off) and `across` (selected with
/// it), each recorded with it (the same start and length, no comp), with
/// their recordings (`warp::base_of`) and track names.
pub fn partners(
    p: &Project,
    clip: u32,
    across: &[u32],
    groups_off: bool,
) -> Vec<(u32, (String, u64), String)> {
    let Some((t, c)) = p.find_clip(clip) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Some(b) = crate::warp::base_of(c) else {
        return out;
    };
    out.push((c.id, b, t.name.clone()));
    let frames = clip_frames(c);
    let mut cands: Vec<u32> = Vec::new();
    if !groups_off {
        for m in crate::groups::mates(p, t.id) {
            if let Some(x) = crate::groups::partner(p, c, m, false) {
                cands.push(x.id);
            }
        }
    }
    cands.extend(across.iter().copied());
    for id in cands {
        let Some((xt, x)) = p.find_clip(id) else {
            continue;
        };
        let together = (x.start - c.start).abs() < 1e-9 && clip_frames(x) == frames;
        if out.iter().any(|o| o.0 == id) || !together || !x.comp.is_empty() {
            continue;
        }
        if let Some(b) = crate::warp::base_of(x) {
            out.push((id, b, xt.name.clone()));
        }
    }
    out
}

/// 1.12.1: `clips` (from `partners`) read from the takes they play
/// instead of their recordings: what TIMING CHECK and `nirudaw timing`
/// measure (after QUANTIZE AUDIO, the warped takes).
pub fn as_played(
    p: &Project,
    clips: Vec<(u32, (String, u64), String)>,
) -> Vec<(u32, (String, u64), String)> {
    clips
        .into_iter()
        .map(|(id, b, name)| {
            let f = p
                .find_clip(id)
                .and_then(|(_, c)| crate::warp::played_of(c))
                .unwrap_or(b);
            (id, f, name)
        })
        .collect()
}

fn clip_frames(c: &Clip) -> u64 {
    match &c.data {
        ClipData::Audio { frames, .. } => *frames,
        _ => 0,
    }
}

/// The sum QUANTIZE AUDIO finds the hits on: frames `a..b` of each of
/// `files` (file, frame at clip frame 0), each file's channels averaged,
/// and the files' rate.
pub fn sum_mono(
    dir: &Path,
    files: &[(String, u64)],
    a: u64,
    b: u64,
) -> Result<(Vec<f32>, u32), String> {
    use crate::engine::media::Media;
    let mut rate = 0;
    let mut sum: Vec<f32> = Vec::new();
    for (file, src) in files {
        let m = Media::open(&dir.join(file))?;
        if rate == 0 {
            rate = m.rate;
        }
        let s = (src + a).min(m.frames);
        let e = (src + b).min(m.frames);
        let k = m.channels.clamp(1, 2);
        if sum.len() < (e - s) as usize {
            sum.resize((e - s) as usize, 0.0);
        }
        for (j, f) in (s..e).enumerate() {
            let v: f32 = (0..k).map(|ch| m.sample(f, ch)).sum::<f32>() / k as f32;
            sum[j] += if v.is_finite() { v } else { 0.0 };
        }
    }
    Ok((sum, rate))
}

/// The project samples a TRACK reference is read over for frames
/// `range` of a clip starting at sample `s0`.
pub fn ref_span(s0: f64, range: (u64, u64), rate: u32) -> (u64, u64) {
    let pad = REF_PAD_S * rate as f64;
    (
        (s0 + range.0 as f64 - pad).max(0.0) as u64,
        (s0 + range.1 as f64 + pad).max(0.0) as u64,
    )
}

/// The reference track's hits (project samples, in order) over `span`.
pub fn ref_hits(dir: &Path, p: &Project, track: u32, span: (u64, u64)) -> Result<Vec<f64>, String> {
    let on = crate::tempofrom::onsets(dir, p, &[track], span.0, span.1, 0.5, &mut |_| {})?;
    Ok(on
        .iter()
        .map(|o| (o.t * p.sample_rate as f64).round())
        .collect())
}

/// QUANTIZE AUDIO's `Quant` from its dialog values (GRID index into
/// `groove::GRIDS`, STRENGTH, SWING and WINDOW in percent, CROSSFADE in
/// ms) at sample rate `rate`: the dialog and the command make it alike.
pub fn quant_from(
    grid: f32,
    strength: f32,
    swing: f32,
    window: f32,
    xf_ms: f32,
    rate: u32,
) -> Quant {
    let g = (grid.round().max(0.0) as usize).min(crate::groove::GRIDS.len() - 1);
    Quant {
        grid: crate::groove::GRIDS[g].1,
        strength: strength as f64 / 100.0,
        swing: swing as f64 / 100.0,
        window: window as f64 / 100.0,
        xf: ((xf_ms as f64 * rate as f64 / 1000.0).round().max(0.0) as u64).max(1),
    }
}

/// Every setting of a QUANTIZE AUDIO run.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub source: crate::warp::Source,
    pub q: Quant,
    pub opts: Opts,
    /// SENSITIVITY (0..1).
    pub sens: f32,
    /// TRACK's track.
    pub ref_track: Option<u32>,
}

/// What a run on one clip found and would do: the hits (frames of the
/// clip), their moves and timing errors, and the job for the engine.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub attacks: Vec<u64>,
    pub moves: Vec<i64>,
    pub errors: Vec<Option<f64>>,
    pub job: Job,
}

/// A warp render for the engine: exactly `ToEngine::Warp`.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub what: String,
    pub clips: Vec<u32>,
    pub guide: Vec<u32>,
    pub marks: Vec<(u64, u64)>,
    pub span: (u64, u64),
    pub how: crate::warp::How,
    pub xf: u64,
    pub replace: bool,
}

impl Job {
    pub fn message(self) -> crate::ipc::ToEngine {
        crate::ipc::ToEngine::Warp {
            what: self.what,
            clips: self.clips,
            guide: self.guide,
            marks: self.marks,
            span: self.span,
            how: self.how,
            xf: self.xf,
            replace: self.replace,
        }
    }
}

/// The markers APPLY renders from the hits and their moves (every hit:
/// the ones that stay hold the sound around the ones that move).
pub fn marks(attacks: &[u64], moves: &[i64]) -> Vec<(u64, u64)> {
    attacks
        .iter()
        .zip(moves)
        .map(|(a, m)| (*a, (*a as i64 + m).max(0) as u64))
        .collect()
}

/// QUANTIZE AUDIO on clip `clip` of `p` (frames `range` of it, None:
/// all) with `clips` (`partners`: the clip first) and the GUIDE `guide`
/// (0: all, else the n-th of `clips`): as the dialog's APPLY does.
pub fn run(
    dir: &Path,
    p: &Project,
    clips: &[(u32, (String, u64), String)],
    guide: usize,
    range: Option<(u64, u64)>,
    s: &Settings,
) -> Result<Run, String> {
    let (_, c) = p
        .find_clip(clips.first().ok_or("no clip")?.0)
        .ok_or("no such clip")?;
    let frames = clip_frames(c);
    let range = range
        .map(|(a, b)| (a.min(frames), b.min(frames)))
        .filter(|(a, b)| b > a)
        .unwrap_or((0, frames));
    let files: Vec<(String, u64)> = if guide == 0 {
        clips.iter().map(|x| x.1.clone()).collect()
    } else {
        clips
            .get(guide - 1)
            .map(|x| vec![x.1.clone()])
            .unwrap_or_default()
    };
    let (mono, rate) = sum_mono(dir, &files, range.0, range.1)?;
    let hits = crate::warp::detect(&mono, rate.max(1), s.source, s.sens);
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let s0 = tm.beat_to_sample(c.start);
    let refs = match (s.opts.reference, s.ref_track) {
        (Reference::Track, Some(t)) => ref_hits(dir, p, t, ref_span(s0, range, p.sample_rate))?,
        (Reference::Track, None) => return Err("REFERENCE TRACK: which track?".into()),
        _ => Vec::new(),
    };
    Ok(apply_found(
        c, clips, guide, range, &mono, &hits, rate, s0, &tm, s, &refs,
    ))
}

/// The moves and the job from the hits `hits` (frames of the range) of
/// `mono` (the guide over the range): what the dialog computes once its
/// analysis is in.
#[allow(clippy::too_many_arguments)]
pub fn apply_found(
    c: &Clip,
    clips: &[(u32, (String, u64), String)],
    guide: usize,
    range: (u64, u64),
    mono: &[f32],
    hits: &[u64],
    rate: u32,
    s0: f64,
    tm: &TempoMap,
    s: &Settings,
    refs: &[f64],
) -> Run {
    let attacks: Vec<u64> = hits.iter().map(|h| h + range.0).collect();
    let lv = levels(mono, hits, rate);
    let moves = moves(&attacks, s0, tm, &s.q, &s.opts, refs, &lv);
    let errors = errors(&attacks, s0, tm, &s.q, &s.opts, refs, &lv);
    let guide_ids = match guide {
        0 => Vec::new(),
        g => clips.get(g - 1).map(|x| x.0).into_iter().collect(),
    };
    Run {
        job: Job {
            what: "Quantize audio".into(),
            clips: clips.iter().map(|x| x.0).collect(),
            guide: guide_ids,
            marks: marks(&attacks, &moves),
            span: range,
            how: s.source.how(),
            xf: s.q.xf,
            replace: crate::warp::warp_of(c).is_some(),
        },
        attacks,
        moves,
        errors,
    }
}

#[cfg(test)]
mod tests;

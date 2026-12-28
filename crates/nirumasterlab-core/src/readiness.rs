//! "Ready to release": a traffic light per deliverable, every warning
//! with a concrete suggestion and, where one exists, a one-click fix; and
//! the check of the mixes coming in.
//!
//! Before a render the lights come from what the app has measured (each
//! track's master through the chain as it is set) and the project
//! (lengths, sides, metadata): a preflight with the same rules as the
//! render's checks where the measurements allow. After a render of the
//! same settings, the render's own reports decide. Fixes are plain
//! changes of the project and the master's values (`apply`), so the app
//! makes each one an undoable step and the change is heard at once.
use crate::analysis::Analysis;
use crate::checks::{Check, Level};
use crate::deliver;
use crate::easy::STYLES;
use crate::params::*;
use crate::project::Project;
use crate::report::Report;

/// The deliverables of the summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Digital,
    Cd,
    Vinyl,
    Tape,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Digital, Kind::Cd, Kind::Vinyl, Kind::Tape];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Digital => "Digital",
            Kind::Cd => "CD",
            Kind::Vinyl => "Vinyl",
            Kind::Tape => "Tape",
        }
    }

    pub fn enabled(self, p: &Project) -> bool {
        match self {
            Kind::Digital => p.deliver.digital,
            Kind::Cd => p.deliver.cd,
            Kind::Vinyl => p.deliver.vinyl,
            Kind::Tape => p.deliver.tape,
        }
    }
}

/// A one-click fix.
#[derive(Clone, Debug, PartialEq)]
pub enum Fix {
    /// Mono below this frequency (Hz).
    MonoBelow(f32),
    /// The master's true-peak ceiling (dBTP).
    Ceiling(f32),
    /// The digital deliverable's own ceiling (dBTP).
    DigitalCeiling(f32),
    /// The loudness target (LUFS).
    Loudness(f32),
    /// Less air and more de-essing (bright tracks near a record's label).
    TameHighs,
    /// More de-essing.
    DeEss,
    /// Move track `t` one place earlier (inner grooves).
    MoveEarlier(usize),
    /// Put track `t` on side `side` (a side that is too long).
    Side(usize, String),
    /// A longer tape.
    TapeKind(String),
    /// Restore an over-limited mix: track `t`'s repair (0.15).
    Restore(usize),
    /// 0.60: fixes that work only where the problem is: (track, fix).
    Spots(Vec<(usize, crate::spots::SpotFix)>),
    /// 0.60: more Clarity (the dynamic mud and harshness cuts), by this.
    Clarity(f32),
    /// 0.60: a steadier low band (more multiband), by this.
    SteadyLows(f32),
}

impl Fix {
    /// The button's words.
    pub fn label(&self) -> String {
        match self {
            Fix::MonoBelow(f) => format!("Mono below {f:.0} Hz"),
            Fix::Ceiling(c) => format!("Ceiling {c:.1} dBTP"),
            Fix::DigitalCeiling(c) => format!("Digital ceiling {c:.1}"),
            Fix::Loudness(l) => format!("Target {l:.1} LUFS"),
            Fix::TameHighs => "Tame the highs".into(),
            Fix::DeEss => "More de-ess".into(),
            Fix::MoveEarlier(t) => format!("Track {} earlier", t + 1),
            Fix::Side(t, s) => format!("Track {} to side {s}", t + 1),
            Fix::TapeKind(k) => format!("Use a {k}"),
            Fix::Restore(t) => format!("Restore track {}", t + 1),
            Fix::Spots(v) if v.len() == 1 => v[0].1.label(),
            Fix::Spots(v) => format!("Fix these {} places", v.len()),
            Fix::Clarity(d) => format!("Clarity {d:+.0}"),
            Fix::SteadyLows(d) => format!("Steadier lows {d:+.0}"),
        }
    }

    /// Whether it changes the sound (an undo step of the master too).
    pub fn sound(&self) -> bool {
        matches!(
            self,
            Fix::MonoBelow(_)
                | Fix::Ceiling(_)
                | Fix::Loudness(_)
                | Fix::TameHighs
                | Fix::DeEss
                | Fix::Clarity(_)
                | Fix::SteadyLows(_)
        )
    }
}

/// One thing to look at.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub level: Level,
    pub code: &'static str,
    pub text: String,
    /// What to do, in words, when there is no button for it.
    pub hint: String,
    pub fix: Option<Fix>,
    /// 0.60: where it happens (the track's own time when the span has no
    /// track: the mixes' check).
    pub at: Vec<crate::checks::Span>,
    /// 0.60: a fix that works only in those places (one undo step).
    pub place_fix: Option<Fix>,
}

impl Issue {
    fn new(level: Level, code: &'static str, text: String, fix: Option<Fix>) -> Issue {
        Issue {
            level,
            code,
            text,
            hint: String::new(),
            fix,
            at: Vec::new(),
            place_fix: None,
        }
    }

    /// With places, and the fix for those places a check's code has.
    pub fn at(mut self, at: Vec<crate::checks::Span>) -> Issue {
        self.place_fix = place_fix(self.code, &at);
        self.at = at;
        self
    }
}

/// The fix that works only where a check found its problem, for the
/// checks that have one: out of phase moments (narrowed there), lows not
/// mono (mono below 200 Hz there), sibilance (de-essed harder there),
/// clipping in a mix (restored there). Places without a track get none.
pub fn place_fix(code: &str, at: &[crate::checks::Span]) -> Option<Fix> {
    use crate::spots::{FixKind, SpotFix, MONO_HZ};
    let (kind, amount) = match code {
        "vinyl.phase" => (FixKind::Narrow, 6.0),
        "vinyl.low_mono" | "low.mono" => (FixKind::Mono, MONO_HZ),
        "vinyl.sibilance" => (FixKind::DeEss, 6.0),
        "mix.clipped" => (FixKind::Restore, RESTORE_FIX),
        _ => return None,
    };
    let v: Vec<(usize, SpotFix)> = at
        .iter()
        .filter_map(|s| s.in_track())
        .map(|(t, a, b)| {
            (
                t,
                SpotFix {
                    kind,
                    start: (a - 0.25).max(0.0),
                    end: b + 0.25,
                    amount,
                },
            )
        })
        .collect();
    (!v.is_empty()).then_some(Fix::Spots(v))
}

/// One deliverable's light.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub kind: Kind,
    pub level: Level,
    pub issues: Vec<Issue>,
    /// From the render's report (else the preflight).
    pub rendered: bool,
}

/// What the summary knows.
pub struct Input<'a> {
    pub project: &'a Project,
    /// The master's values (the macros live in the app, not the project).
    pub master: &'a [f32],
    /// Each track's master measurement, when there is one.
    pub masters: Vec<Option<&'a Analysis>>,
    /// Each track's length (seconds, its clips joined).
    pub lengths: Vec<f64>,
    /// The render's reports when they were made with these settings.
    pub reports: Option<&'a [Report]>,
}

fn get(v: &[f32], i: usize) -> f32 {
    v.get(i).copied().unwrap_or(PARAMS[i].default)
}

/// The style the project is mastered in (its style, else its preset's).
pub fn style_of(p: &Project) -> Option<usize> {
    if !p.style.is_empty() {
        if let Some(i) = crate::easy::style_index(&p.style) {
            return Some(i);
        }
    }
    crate::easy::style_of_preset(&p.preset)
}

/// Places in track `i`'s own time.
fn on_track(mut at: Vec<crate::checks::Span>, i: usize) -> Vec<crate::checks::Span> {
    for s in at.iter_mut() {
        s.track = Some((i, 0.0));
    }
    at
}

fn mmss(s: f64) -> String {
    format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32)
}

/// The tracks on each side (vinyl or tape) in order: (side, tracks).
pub fn sides(p: &Project, lengths: &[f64], max: f64) -> Vec<(String, Vec<usize>)> {
    let explicit: Vec<String> = p.tracks.iter().map(|t| t.side.clone()).collect();
    let names = deliver::split_sides(lengths, &explicit, 2, max);
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, s) in names.into_iter().enumerate() {
        match out.iter_mut().find(|x| x.0 == s) {
            Some(x) => x.1.push(i),
            None => out.push((s, vec![i])),
        }
    }
    out
}

fn side_fix(sides: &[(String, Vec<usize>)], k: usize, lengths: &[f64], max: f64) -> Option<Fix> {
    let len = |v: &[usize]| {
        v.iter()
            .map(|&i| lengths.get(i).copied().unwrap_or(0.0))
            .sum::<f64>()
    };
    let (_, tracks) = &sides[k];
    // The last track to the next side, or the first to the side before,
    // when that side has room for it; else a new side.
    if let Some(&last) = tracks.last() {
        if tracks.len() > 1 {
            match sides.get(k + 1) {
                Some((next, nt)) if len(nt) + lengths[last] <= max => {
                    return Some(Fix::Side(last, next.clone()));
                }
                None => return Some(Fix::Side(last, deliver::side_name(k + 1))),
                _ => {}
            }
        }
    }
    if let (Some(&first), Some((prev, pt))) = (tracks.first(), k.checked_sub(1).map(|j| &sides[j]))
    {
        if tracks.len() > 1 && len(pt) + lengths[first] <= max {
            return Some(Fix::Side(first, prev.clone()));
        }
    }
    None
}

/// The preflight of one deliverable.
/// The CD's codes and CD-Text, checked before the render by the same
/// rules the render applies (`cd::red_book_checks`): an invalid UPC/EAN or
/// ISRC (the DDP writer refuses them), duplicate ISRCs, CD-Text that
/// ISO-8859-1 cannot carry or that needs more than one block. Before 0.16
/// these were found only after the whole render.
fn disc_codes_and_text(p: &Project) -> Vec<Issue> {
    use crate::cd::{normalize_isrc, normalize_upc, CdTrack, Disc};
    let d = &p.deliver;
    let n = p.tracks.len();
    // Positions stand in (one minute a track): only the code and text
    // checks are taken.
    let step = 75 * 60;
    let mut disc = Disc {
        upc_ean: normalize_upc(&p.album.upc),
        total_sectors: (n as u32 + 1) * step,
        ..Default::default()
    };
    if d.cd_text {
        disc.title = p.album.title.clone();
        disc.performer = p.album.artist.clone();
        disc.genre = p.album.genre.clone();
        disc.message = p.album.comment.clone();
    }
    for (i, t) in p.tracks.iter().enumerate() {
        let start = i as u32 * step + 150;
        let mut tr = CdTrack {
            isrc: normalize_isrc(&t.isrc),
            pregap_start: if i == 0 { 0 } else { start - 150 },
            start,
            ..Default::default()
        };
        if d.cd_text {
            tr.title = t.name();
            tr.performer = if t.artist.is_empty() {
                p.album.artist.clone()
            } else {
                t.artist.clone()
            };
            tr.composer = t.composer.clone();
        }
        disc.tracks.push(tr);
    }
    let taken = [
        "cd.isrc_syntax",
        "cd.isrc_duplicate",
        "cd.upc",
        "cd.cdtext_charset",
        "cd.cdtext_size",
        "cd.cdtext_field_length",
    ];
    crate::cd::red_book_checks(&disc)
        .into_iter()
        .filter(|c| taken.contains(&c.code) && matches!(c.level, Level::Warn | Level::Fail))
        .map(|c| {
            let mut x = Issue::new(c.level, c.code, c.message, None);
            x.hint = match c.code {
                "cd.isrc_syntax" | "cd.isrc_duplicate" => {
                    "Twelve characters, like SEABC2600001, one per track (Album page)".into()
                }
                "cd.upc" => "13 digits, or 12 for a UPC-A (Album page)".into(),
                _ => "Shorten or change the text (Album page)".into(),
            };
            x
        })
        .collect()
}

fn preflight(kind: Kind, inp: &Input) -> Vec<Issue> {
    let p = inp.project;
    let d = &p.deliver;
    let m = inp.master;
    let mut v = Vec::new();
    let names: Vec<String> = p.tracks.iter().map(|t| t.name()).collect();
    let target = get(m, LOUDNESS);
    let measured: Vec<(usize, &Analysis)> = inp
        .masters
        .iter()
        .enumerate()
        .filter_map(|(i, a)| a.map(|a| (i, a)))
        .collect();
    let loudest = measured
        .iter()
        .map(|(_, a)| a.integrated)
        .fold(f32::NEG_INFINITY, f32::max);
    match kind {
        Kind::Digital => {
            // Encoders the render would miss (it would warn only at the end).
            let missing = [
                (
                    d.mp3,
                    crate::codec::have_lame() || crate::codec::ffmpeg_has_mp3(),
                    "mp3.encoder",
                    "MP3 is on but there is no encoder: install lame (or ffmpeg)",
                ),
                (
                    d.aac,
                    crate::codec::ffmpeg_has_aac(),
                    "aac.encoder",
                    "AAC is on but there is no encoder: install ffmpeg",
                ),
                (
                    d.opus,
                    crate::codec::ffmpeg_has_opus(),
                    "opus.encoder",
                    "Opus is on but there is no encoder: install ffmpeg with libopus",
                ),
            ];
            for (on, have, code, text) in missing {
                if on && !have {
                    v.push(Issue::new(Level::Warn, code, text.into(), None));
                }
            }
            let ceiling = deliver::digital_ceiling(d.digital_ceiling, target);
            for (i, a) in &measured {
                if a.true_peak > -0.1 {
                    v.push(
                        Issue::new(
                            Level::Fail,
                            "tp.ceiling",
                            format!(
                                "{}: true peak {:+.1} dBTP, the limiter has no room",
                                names[*i], a.true_peak
                            ),
                            Some(Fix::Ceiling(-1.0)),
                        )
                        .at(on_track(a.peaks_over(-0.1), *i)),
                    );
                }
            }
            // Dense masters overshoot in MP3 and AAC (see deliver).
            if loudest > -12.0 && ceiling > -1.5 {
                v.push(Issue::new(
                    Level::Warn,
                    "codec.clip",
                    format!(
                        "Loud master ({loudest:.1} LUFS) with a {ceiling:.1} dBTP ceiling: MP3 and AAC may clip"
                    ),
                    Some(Fix::DigitalCeiling(-2.0)),
                ));
            }
            if let Some(s) = style_of(p).map(|i| &STYLES[i]) {
                if loudest > s.too_loud() {
                    v.push(Issue::new(
                        Level::Warn,
                        "loudness.style",
                        format!(
                            "{loudest:.1} LUFS is louder than {} usually goes",
                            s.name.to_lowercase()
                        ),
                        Some(Fix::Loudness(s.lufs[1])),
                    ));
                }
            }
            for (i, a) in &measured {
                if a.low_correlation < 0.3 && get(m, MONO_BELOW) < 100.0 {
                    v.push(
                        Issue::new(
                            Level::Warn,
                            "low.mono",
                            format!(
                                "{}: the low end is not mono (correlation {:.2} below 150 Hz)",
                                names[*i], a.low_correlation
                            ),
                            Some(Fix::MonoBelow(120.0)),
                        )
                        .at(on_track(a.low_wide_below(0.3), *i)),
                    );
                    break;
                }
            }
        }
        Kind::Cd => {
            let n = p.tracks.len();
            let total: f64 = inp.lengths.iter().sum::<f64>() + 2.0;
            if n == 0 || n > 99 {
                v.push(Issue::new(
                    Level::Fail,
                    "cd.track_count",
                    format!("{n} tracks: a CD holds 1 to 99"),
                    None,
                ));
            }
            if total > 79.0 * 60.0 + 57.0 {
                let mut i = Issue::new(
                    Level::Fail,
                    "cd.total_length",
                    format!("{} is longer than a CD (79:57)", mmss(total)),
                    None,
                );
                i.hint = "Take a track off the CD or make it two discs".into();
                v.push(i);
            } else if total > 74.0 * 60.0 {
                v.push(Issue::new(
                    Level::Warn,
                    "cd.total_length",
                    format!(
                        "{}: over 74:00, some plants and players object",
                        mmss(total)
                    ),
                    None,
                ));
            }
            for (i, l) in inp.lengths.iter().enumerate() {
                if *l > 0.0 && *l < 4.0 {
                    v.push(Issue::new(
                        Level::Fail,
                        "cd.track_min_length",
                        format!("{}: {l:.1} s, a CD track needs at least 4 s", names[i]),
                        None,
                    ));
                }
            }
            v.extend(disc_codes_and_text(p));
            for (i, a) in &measured {
                if a.true_peak > d.cd_ceiling.min(-0.1) + 1.0 {
                    v.push(Issue::new(
                        Level::Warn,
                        "tp.ceiling",
                        format!("{}: peaks at {:+.1} dBTP", names[*i], a.true_peak),
                        Some(Fix::Ceiling(d.cd_ceiling.min(-0.1))),
                    ));
                }
            }
        }
        Kind::Vinyl => {
            let limits = deliver::vinyl_side_limits(d.vinyl_size, d.vinyl_rpm);
            let ss = sides(p, &inp.lengths, limits.1);
            for (k, (side, tracks)) in ss.iter().enumerate() {
                let secs: f64 = tracks.iter().map(|&i| inp.lengths[i]).sum();
                if secs > limits.1 {
                    let mut x = Issue::new(
                        Level::Fail,
                        "vinyl.side_length",
                        format!(
                            "Side {side}: {} is longer than {} for {} inch at {} rpm",
                            mmss(secs),
                            mmss(limits.1),
                            d.vinyl_size,
                            d.vinyl_rpm
                        ),
                        side_fix(&ss, k, &inp.lengths, limits.1),
                    );
                    x.hint = "Move a track to another side, or choose 12 inch / 33 rpm".into();
                    v.push(x);
                } else if secs > limits.0 {
                    v.push(Issue::new(
                        Level::Warn,
                        "vinyl.side_length",
                        format!(
                            "Side {side}: {} is past the comfortable {}; it will be cut quieter",
                            mmss(secs),
                            mmss(limits.0)
                        ),
                        side_fix(&ss, k, &inp.lengths, limits.0),
                    ));
                }
                // Inner grooves: bright tracks in the last part of a side.
                let mut start = 0.0;
                for (pos, &i) in tracks.iter().enumerate() {
                    if let Some(a) = inp.masters.get(i).copied().flatten() {
                        if start > secs * 0.6 && (a.hf_db > -20.0 || a.sibilance_db > 10.0) {
                            let fix = if pos > 0 {
                                Fix::MoveEarlier(i)
                            } else {
                                Fix::TameHighs
                            };
                            let mut at = a.bright_over(-20.0);
                            at.extend(a.sibilance_over(10.0));
                            at.sort_by(|x, y| x.start.total_cmp(&y.start));
                            v.push(
                                Issue::new(
                                    Level::Warn,
                                    "vinyl.inner_groove",
                                    format!(
                                        "Side {side}: {} is bright and near the label (inner groove distortion)",
                                        names[i]
                                    ),
                                    Some(fix),
                                )
                                .at(on_track(at, i)),
                            );
                        }
                        if a.sibilance_db > 12.0 {
                            v.push(
                                Issue::new(
                                    Level::Warn,
                                    "vinyl.sibilance",
                                    format!(
                                        "{}: strong sibilance ({:.1} dB) for the cutter",
                                        names[i], a.sibilance_db
                                    ),
                                    Some(Fix::DeEss),
                                )
                                .at(on_track(a.sibilance_over(12.0), i)),
                            );
                        }
                    }
                    start += inp.lengths[i];
                }
            }
        }
        Kind::Tape => {
            let max = deliver::tape_side_seconds(&d.tape_kind);
            let ss = sides(p, &inp.lengths, max);
            for (k, (side, tracks)) in ss.iter().enumerate() {
                let secs: f64 = tracks.iter().map(|&i| inp.lengths[i]).sum();
                if secs > max {
                    let fix = side_fix(&ss, k, &inp.lengths, max).or_else(|| {
                        let longer = match d.tape_kind.as_str() {
                            "C46" => Some("C60"),
                            "C60" => Some("C90"),
                            _ => None,
                        };
                        longer.map(|s| Fix::TapeKind(s.into()))
                    });
                    v.push(Issue::new(
                        Level::Fail,
                        "tape.side_length",
                        format!(
                            "Side {side}: {} does not fit a {} side ({})",
                            mmss(secs),
                            d.tape_kind,
                            mmss(max)
                        ),
                        fix,
                    ));
                }
            }
        }
    }
    v
}

/// The fix for a check of a render's report.
fn fix_for(c: &Check, inp: &Input) -> Option<Fix> {
    let m = inp.master;
    match c.code {
        "tp.ceiling" => Some(Fix::Ceiling((get(m, CEILING) - 0.5).max(-6.0))),
        "codec.clip" | "codec.peak" => {
            let now =
                deliver::digital_ceiling(inp.project.deliver.digital_ceiling, get(m, LOUDNESS));
            Some(Fix::DigitalCeiling((now - 0.5).max(-3.0)))
        }
        "vinyl.low_mono" => Some(Fix::MonoBelow(150.0)),
        "vinyl.inner_groove" | "vinyl.hf" => Some(Fix::TameHighs),
        "vinyl.sibilance" => Some(Fix::DeEss),
        "loudness.target" | "plr.low" => {
            style_of(inp.project).map(|i| Fix::Loudness(STYLES[i].lufs[1]))
        }
        _ => None,
    }
}

fn from_report(r: &Report, inp: &Input) -> Vec<Issue> {
    r.checks
        .iter()
        .filter(|c| c.level >= Level::Warn)
        .map(|c| Issue::new(c.level, c.code, c.message.clone(), fix_for(c, inp)).at(c.at.clone()))
        .collect()
}

/// The light of every deliverable that is switched on.
pub fn summary(inp: &Input) -> Vec<Status> {
    let p = inp.project;
    let mut out = Vec::new();
    for k in Kind::ALL {
        if !k.enabled(p) {
            continue;
        }
        let rep = inp
            .reports
            .and_then(|rs| rs.iter().find(|r| r.kind == k.name()));
        let (issues, rendered) = match rep {
            Some(r) => {
                // Side lengths and the like are known before a render too;
                // keep the report's view but add fixes found here.
                let mut v = from_report(r, inp);
                for i in preflight(k, inp) {
                    if !v.iter().any(|x| x.code == i.code) {
                        v.push(i);
                    }
                }
                (v, true)
            }
            None => (preflight(k, inp), false),
        };
        let level = issues.iter().map(|i| i.level).max().unwrap_or(Level::Pass);
        out.push(Status {
            kind: k,
            level,
            issues,
            rendered,
        });
    }
    out
}

/// Apply a fix to the project and the master's values; returns a line for
/// the status bar.
pub fn apply(fix: &Fix, p: &mut Project, master: &mut [f32]) -> String {
    fn set(master: &mut [f32], i: usize, v: f32) {
        if let Some(x) = master.get_mut(i) {
            *x = PARAMS[i].sanitize(v);
        }
    }
    match fix {
        Fix::MonoBelow(f) => {
            let now = get(master, MONO_BELOW);
            set(master, MONO_BELOW, now.max(*f));
            format!("Mono below {f:.0} Hz")
        }
        Fix::Ceiling(c) => {
            set(master, CEILING, *c);
            format!("Ceiling {c:.1} dBTP")
        }
        Fix::DigitalCeiling(c) => {
            p.deliver.digital_ceiling = c.clamp(-6.0, -0.1);
            format!("Digital ceiling {c:.1} dBTP")
        }
        Fix::Loudness(l) => {
            set(master, LOUDNESS, *l);
            format!("Target {l:.1} LUFS")
        }
        Fix::TameHighs => {
            let a = get(master, AIR);
            let d = get(master, DEESS);
            set(master, AIR, a - 15.0);
            set(master, DEESS, d + 20.0);
            "Less air, more de-essing".into()
        }
        Fix::DeEss => {
            let d = get(master, DEESS);
            set(master, DEESS, d + 25.0);
            "More de-essing".into()
        }
        Fix::MoveEarlier(t) => {
            if *t > 0 && *t < p.tracks.len() {
                crate::timeline::reorder_track(p, *t, t - 1);
            }
            format!("Track {} moved earlier", t + 1)
        }
        Fix::Side(t, s) => {
            // Explicit sides from here on: the tracks before keep theirs.
            let n = p.tracks.len();
            if *t < n {
                if p.tracks.iter().all(|x| x.side.trim().is_empty()) {
                    p.tracks[0].side = "A".into();
                }
                p.tracks[*t].side = s.clone();
                if let Some(next) = p.tracks.get_mut(t + 1) {
                    if next.side.trim().is_empty() {
                        next.side = s.clone();
                    }
                }
            }
            format!("Track {} to side {s}", t + 1)
        }
        Fix::TapeKind(k) => {
            p.deliver.tape_kind = k.clone();
            format!("Tape: {k}")
        }
        Fix::Spots(v) => {
            let mut n = 0;
            for (t, f) in v {
                if let Some(tr) = p.tracks.get_mut(*t) {
                    // A fix of the same kind over the same place is
                    // replaced, not stacked.
                    tr.spot_fixes
                        .retain(|x| !(x.kind == f.kind && x.start < f.end && f.start < x.end));
                    tr.spot_fixes.push(f.clone());
                    n += 1;
                }
            }
            match v.as_slice() {
                [(t, f)] => format!("Track {}: {}", t + 1, f.line()),
                _ => format!("{n} places fixed"),
            }
        }
        Fix::Clarity(d) => {
            let c = get(master, CLARITY);
            set(master, CLARITY, c + d);
            format!("Clarity {:.0}", get(master, CLARITY))
        }
        Fix::SteadyLows(d) => {
            let c = get(master, MB_AMOUNT);
            set(master, MB_AMOUNT, c + d);
            format!("Multiband {:.0}", get(master, MB_AMOUNT))
        }
        Fix::Restore(t) => {
            if let Some(tr) = p.tracks.get_mut(*t) {
                let mut all = tr.all_clips();
                for c in all.iter_mut() {
                    if c.repair.restore <= 0.0 {
                        c.repair.restore = RESTORE_FIX;
                    }
                }
                tr.set_all_clips(all);
            }
            format!(
                "Restore on track {} (its Repair on the Timeline; 0 turns it off)",
                t + 1
            )
        }
    }
}

/// The Restore amount the input check's fix sets.
pub const RESTORE_FIX: f32 = 50.0;

// ---------------------------------------------------------------- input

/// How to render a mix for mastering from REAPER, in plain words.
pub const REAPER_HELP: &str = "From REAPER: File > Render, WAV, 24 bit PCM or 32 bit float, the project's sample rate, Dither and Normalize off, no limiter on the master, peaks around -3 dBFS. Or run the action NIRUX - Send to MASTERLAB.";

/// The check of a mix coming in: limited, clipped, no headroom, DC, the
/// format. `rate` and `bits` from the file's header; `album_rate` the
/// rate most mixes have.
pub fn input_check(a: &Analysis, bits: u32, rate: u32, album_rate: u32) -> Vec<Issue> {
    let mut v = Vec::new();
    if a.integrated < -70.0 {
        v.push(Issue::new(
            Level::Warn,
            "mix.silent",
            "The mix is silent".into(),
            None,
        ));
        return v;
    }
    if a.clipped_samples > 0 {
        let mut i = Issue::new(
            Level::Warn,
            "mix.clipped",
            format!(
                "Clipped: {} samples at full scale in runs",
                a.clipped_samples
            ),
            None,
        )
        .at(a.clipping());
        i.hint = "Render again with the master fader lower (peaks near -3 dBFS), or use Restore if you cannot".into();
        v.push(i);
    }
    if a.plr < 9.0 && a.integrated > -13.0 {
        let mut i = Issue::new(
            Level::Warn,
            "mix.limited",
            format!(
                "Already limited: {:.1} LUFS with {:.1} dB from peak to loudness",
                a.integrated, a.plr
            ),
            None,
        );
        i.hint =
            "Bypass the limiter on REAPER's master and render again, or use Restore if you cannot"
                .into();
        v.push(i);
    } else if a.sample_peak > -0.3 && a.clipped_samples == 0 {
        let mut i = Issue::new(
            Level::Warn,
            "mix.headroom",
            format!("No headroom: peaks at {:.1} dBFS", a.sample_peak),
            None,
        );
        i.hint = "Aim for peaks around -3 dBFS".into();
        v.push(i);
    }
    if a.dc[0].abs() > 0.002 || a.dc[1].abs() > 0.002 {
        v.push(Issue::new(
            Level::Info,
            "mix.dc",
            format!(
                "DC offset {:.3} / {:.3} (DC block removes it)",
                a.dc[0], a.dc[1]
            ),
            None,
        ));
    }
    if bits > 0 && bits < 24 {
        let mut i = Issue::new(Level::Info, "mix.bits", format!("{bits}-bit mix"), None);
        i.hint = "24-bit or 32-bit float keeps the quiet detail".into();
        v.push(i);
    }
    if album_rate > 0 && rate > 0 && rate != album_rate {
        v.push(Issue::new(
            Level::Info,
            "mix.rate",
            format!(
                "{:.1} kHz, the other mixes are {:.1} kHz (converted cleanly)",
                rate as f32 / 1000.0,
                album_rate as f32 / 1000.0
            ),
            None,
        ));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Track;

    fn project(n: usize) -> Project {
        let mut p = Project::default();
        for i in 0..n {
            p.tracks.push(Track {
                file: format!("/x/{i}.wav"),
                title: format!("Song {}", i + 1),
                ..Default::default()
            });
        }
        p.preset = "Doom Weight".into();
        p
    }

    fn master(lufs: f32, tp: f32) -> Analysis {
        Analysis {
            integrated: lufs,
            true_peak: tp,
            plr: tp - lufs,
            low_correlation: 0.95,
            low_side_db: -30.0,
            hf_db: -25.0,
            sibilance_db: 4.0,
            ..Default::default()
        }
    }

    fn input<'a>(p: &'a Project, m: &'a [f32], a: &'a [Analysis], lens: Vec<f64>) -> Input<'a> {
        Input {
            project: p,
            master: m,
            masters: a.iter().map(Some).collect(),
            lengths: lens,
            reports: None,
        }
    }

    #[test]
    fn bad_codes_and_text_show_before_the_render() {
        let mut p = project(3);
        p.deliver.cd = true;
        p.deliver.cd_text = true;
        p.album.upc = "1234567890123".into();
        p.tracks[0].isrc = "SEABC2600001".into();
        p.tracks[1].isrc = "SE-ABC-26-00001".into();
        p.tracks[2].isrc = "bad".into();
        p.album.title = "Dubbel \u{4e2d}".into();
        let codes: Vec<(&str, Level)> = disc_codes_and_text(&p)
            .iter()
            .map(|i| (i.code, i.level))
            .collect();
        for want in [
            "cd.upc",
            "cd.isrc_duplicate",
            "cd.isrc_syntax",
            "cd.cdtext_charset",
        ] {
            assert!(
                codes.iter().any(|c| c.0 == want),
                "{want} missing: {codes:?}"
            );
        }
        let mut ok = project(2);
        ok.deliver.cd = true;
        ok.tracks[0].isrc = "SEABC2600001".into();
        ok.tracks[1].isrc = "SEABC2600002".into();
        ok.album.upc = "036000291452".into();
        assert!(disc_codes_and_text(&ok).is_empty());
    }

    #[test]
    fn a_clean_album_is_ready() {
        let p = project(4);
        let m = defaults();
        let a = vec![master(-14.0, -1.0); 4];
        let s = summary(&input(&p, &m, &a, vec![240.0; 4]));
        // Digital and CD by default. A machine without lame or ffmpeg (CI)
        // gets the encoder warnings and nothing else.
        assert_eq!(s.len(), 2);
        for x in &s {
            assert!(!x.rendered, "{s:?}");
            assert!(
                x.issues.iter().all(|i| i.code.ends_with(".encoder")),
                "{s:?}"
            );
            if x.issues.is_empty() {
                assert_eq!(x.level, Level::Pass, "{s:?}");
            }
        }
    }

    #[test]
    fn every_fix_does_what_it_says() {
        let mut p = project(6);
        p.deliver.digital_ceiling = -1.0;
        p.deliver.vinyl = true;
        p.deliver.tape = true;
        let mut m = defaults();
        m[LOUDNESS] = -8.0;
        // A wide low end and a too loud master.
        let mut a = vec![master(-8.0, -1.0); 6];
        a[0].low_correlation = 0.1;
        // Track 6 is bright and last on its side.
        a[5].hf_db = -12.0;
        let lens = vec![300.0; 6];
        let s = summary(&input(&p, &m, &a, lens.clone()));
        let all: Vec<&Issue> = s.iter().flat_map(|x| x.issues.iter()).collect();
        let fix = |code: &str| {
            all.iter()
                .find(|i| i.code == code)
                .and_then(|i| i.fix.clone())
                .unwrap_or_else(|| panic!("no fix for {code}: {all:?}"))
        };
        // Low end not mono: raise Mono below.
        let f = fix("low.mono");
        let mut q = p.clone();
        let mut mm = m.clone();
        apply(&f, &mut q, &mut mm);
        assert!(mm[MONO_BELOW] >= 120.0);
        // Codec clipping: lower the digital ceiling.
        let f = fix("codec.clip");
        apply(&f, &mut q, &mut mm);
        assert_eq!(q.deliver.digital_ceiling, -2.0);
        // Too loud for doom: the balanced target.
        let f = fix("loudness.style");
        assert_eq!(f, Fix::Loudness(-11.0));
        apply(&f, &mut q, &mut mm);
        assert_eq!(mm[LOUDNESS], -11.0);
        // Inner groove: the bright track moves earlier.
        let f = fix("vinyl.inner_groove");
        assert_eq!(f, Fix::MoveEarlier(5));
        let before = q.tracks[5].title.clone();
        apply(&f, &mut q, &mut mm);
        assert_eq!(q.tracks[4].title, before);
        // Tape: two long tracks set on side A do not fit a C60 side.
        let mut t = project(2);
        t.deliver = Default::default();
        t.deliver.digital = false;
        t.deliver.cd = false;
        t.deliver.tape = true;
        t.tracks[0].side = "A".into();
        t.tracks[1].side = "A".into();
        let a2 = vec![master(-14.0, -3.0); 2];
        let s = summary(&input(&t, &m, &a2, vec![1000.0; 2]));
        let i = &s[0].issues[0];
        assert_eq!(i.code, "tape.side_length");
        assert_eq!(i.fix, Some(Fix::Side(1, "B".into())));
        // Labels exist for every fix.
        for i in &all {
            if let Some(f) = &i.fix {
                assert!(!f.label().is_empty());
            }
        }
    }

    #[test]
    fn places_from_a_render_get_their_own_fix() {
        use crate::checks::{Check, Span};
        use crate::spots::FixKind;
        let mut p = project(3);
        p.deliver.vinyl = true;
        let m = defaults();
        let a = vec![master(-14.0, -2.0); 3];
        // The side B report says where (side time, in track 2).
        let mut s1 = Span::new(61.2, 64.8, -0.96, "correlation down to -0.96");
        s1.track = Some((1, 49.0));
        let rep = Report {
            kind: "Vinyl".into(),
            checks: vec![Check::warn("vinyl.phase", "Side B: out of phase moments").at(vec![s1])],
            ..Default::default()
        };
        let reps = vec![rep];
        let mut inp = input(&p, &m, &a, vec![200.0; 3]);
        inp.reports = Some(&reps);
        let s = summary(&inp);
        let vinyl = s.iter().find(|x| x.kind == Kind::Vinyl).unwrap();
        let i = vinyl
            .issues
            .iter()
            .find(|i| i.code == "vinyl.phase")
            .unwrap();
        assert_eq!(i.at.len(), 1);
        let Some(Fix::Spots(v)) = i.place_fix.clone() else {
            panic!("{i:?}");
        };
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].0, 1);
        assert_eq!(v[0].1.kind, FixKind::Narrow);
        assert!((v[0].1.start - 11.95).abs() < 1e-9 && (v[0].1.end - 16.05).abs() < 1e-9);
        // One step: applied, the same place again replaces it.
        let f = Fix::Spots(v);
        let (mut q, mut mm) = (p.clone(), m.clone());
        let line = apply(&f, &mut q, &mut mm);
        assert!(line.contains("Track 2"), "{line}");
        apply(&f, &mut q, &mut mm);
        assert_eq!(q.tracks[1].spot_fixes.len(), 1);
        assert_eq!(mm, m);
        assert!(!f.sound());
        // The album fixes move the macros.
        apply(&Fix::Clarity(20.0), &mut q, &mut mm);
        apply(&Fix::SteadyLows(20.0), &mut q, &mut mm);
        assert_eq!(mm[CLARITY], m[CLARITY] + 20.0);
        assert_eq!(mm[MB_AMOUNT], m[MB_AMOUNT] + 20.0);
        // Checks without a track or without a fix for places get none.
        assert_eq!(
            place_fix("vinyl.phase", &[Span::new(1.0, 2.0, 0.0, "")]),
            None
        );
        assert_eq!(place_fix("tp.ceiling", &reps[0].checks[0].at), None);
    }

    #[test]
    fn a_long_side_says_which_track_to_move() {
        let mut p = project(5);
        p.deliver.vinyl = true;
        p.deliver.digital = false;
        p.deliver.cd = false;
        // Sides set by hand: A has four tracks of 5:30 (22 min, over the
        // 12-inch comfortable 18:00), B has one.
        for (i, t) in p.tracks.iter_mut().enumerate() {
            t.side = if i < 4 { "A".into() } else { "B".into() };
        }
        let m = defaults();
        let a = vec![master(-12.0, -1.0); 5];
        let s = summary(&input(&p, &m, &a, vec![330.0; 5]));
        let i = s[0]
            .issues
            .iter()
            .find(|i| i.code == "vinyl.side_length")
            .unwrap();
        assert_eq!(i.level, Level::Warn);
        assert_eq!(i.fix, Some(Fix::Side(3, "B".into())));
        let mut q = p.clone();
        let mut mm = m.clone();
        apply(i.fix.as_ref().unwrap(), &mut q, &mut mm);
        let s = summary(&input(&q, &mm, &a, vec![330.0; 5]));
        assert!(!s[0].issues.iter().any(|i| i.code == "vinyl.side_length"));
    }

    #[test]
    fn render_reports_decide_after_a_render() {
        let p = project(2);
        let m = defaults();
        let a = vec![master(-14.0, -1.0); 2];
        let rep = Report {
            kind: "Digital".into(),
            checks: vec![
                Check::pass("tp.ceiling", "fine"),
                Check::warn("codec.clip", "AAC would clip"),
            ],
            ..Default::default()
        };
        let reps = vec![rep];
        let mut inp = input(&p, &m, &a, vec![200.0; 2]);
        inp.reports = Some(&reps);
        let s = summary(&inp);
        let d = s.iter().find(|x| x.kind == Kind::Digital).unwrap();
        assert!(d.rendered);
        assert_eq!(d.level, Level::Warn);
        assert!(matches!(d.issues[0].fix, Some(Fix::DigitalCeiling(c)) if c <= -1.5));
        let cd = s.iter().find(|x| x.kind == Kind::Cd).unwrap();
        assert!(!cd.rendered);
    }

    #[test]
    fn the_input_check_explains_bad_mixes() {
        let mut a = master(-9.0, 0.0);
        a.sample_peak = -0.1;
        a.plr = 8.5;
        let v = input_check(&a, 16, 44100, 48000);
        let codes: Vec<&str> = v.iter().map(|i| i.code).collect();
        assert!(codes.contains(&"mix.limited"));
        assert!(codes.contains(&"mix.bits"));
        assert!(codes.contains(&"mix.rate"));
        assert!(v.iter().any(|i| !i.hint.is_empty()));
        let mut b = master(-18.0, -3.0);
        b.sample_peak = -3.2;
        b.clipped_samples = 40;
        b.dc = [0.01, 0.0];
        let codes: Vec<&str> = input_check(&b, 24, 48000, 48000)
            .iter()
            .map(|i| i.code)
            .collect();
        assert_eq!(codes, vec!["mix.clipped", "mix.dc"]);
        let mut c = master(-18.0, -3.0);
        c.sample_peak = -3.0;
        assert!(input_check(&c, 24, 48000, 48000).is_empty());
        assert!(REAPER_HELP.contains("24 bit"));
    }
}

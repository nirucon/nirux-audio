//! 1.12.0 bass-follow: `nirudaw bass-follow` for scripts.
//!
//! `nirudaw bass-follow PROJECT --rhythm TRACK|none --pitch TRACK|key
//! --style NAME [--to TRACK] [--range BEAT:BEAT]... [--songs A,B]
//! [--parts A,B] [--density PCT] [--octave auto|low|mid|high|pops]
//! [--fills on|off] [--humanize PCT] [--strict PCT] [--sensitivity PCT]
//! [--tuning E4|E5|B4|B5|F#4|F#5] [--keyswitches on|off] [--seed N]
//! [--chord PART=ROOT]... [--list] [--apply]`
//!
//! The same line as the dialog's APPLY (`source::read`, `source::line`):
//! without `--apply` it says what it heard and what it would write;
//! `--apply` refuses a project that is open, keeps the project as it
//! was as a version, adds the clip (or one per range) and saves.
use super::source::{self as src, Pitch, Rhythm};
use super::{Bass, Octave, Settings, Style};
use crate::model::{ClipData, Project, TrackKind};
use crate::tempo::TempoMap;
use std::path::PathBuf;

const VALUED: [&str; 18] = [
    "--rhythm",
    "--pitch",
    "--style",
    "--to",
    "--range",
    "--songs",
    "--parts",
    "--density",
    "--octave",
    "--fills",
    "--humanize",
    "--strict",
    "--sensitivity",
    "--tuning",
    "--keyswitches",
    "--seed",
    "--chord",
    "--key",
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

    /// A percentage as 0..1.
    fn pct(&self, f: &str) -> Result<Option<f32>, String> {
        self.get(f)
            .map(|v| {
                v.trim_end_matches('%')
                    .trim()
                    .parse::<f32>()
                    .map(|x| (x / 100.0).clamp(0.0, 1.0))
                    .map_err(|_| format!("{f}: a percentage, not {v:?}"))
            })
            .transpose()
    }

    fn on_off(&self, f: &str) -> Result<Option<bool>, String> {
        self.get(f)
            .map(|v| match v.to_ascii_lowercase().as_str() {
                "on" | "yes" | "1" | "true" => Ok(true),
                "off" | "no" | "0" | "false" => Ok(false),
                _ => Err(format!("{f}: on or off, not {v:?}")),
            })
            .transpose()
    }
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

/// `--rhythm`: none, a track (its kind decides), or kick:NAME, hits:NAME,
/// notes:NAME.
fn rhythm_of(p: &Project, target: u32, s: &str) -> Result<Rhythm, String> {
    if s.eq_ignore_ascii_case("none") {
        return Ok(Rhythm::None);
    }
    let (how, name) = match s.split_once(':') {
        Some((h, n)) if ["kick", "hits", "notes"].contains(&h.to_ascii_lowercase().as_str()) => {
            (Some(h.to_ascii_lowercase()), n)
        }
        _ => (None, s),
    };
    let id = track_id(p, name)?;
    let choices = src::rhythms(p, target);
    let mine: Vec<Rhythm> = choices
        .iter()
        .map(|c| c.0)
        .filter(|r| r.track() == Some(id))
        .collect();
    let pick = match how.as_deref() {
        Some("kick") => mine
            .iter()
            .find(|r| matches!(r, Rhythm::MidiKick(_) | Rhythm::AudioKick(..)))
            .copied()
            .or_else(|| {
                let t = p.track(id)?;
                let close =
                    crate::drumsmidi::piece_of_name(&t.name) == Some(crate::drumsmidi::Piece::Kick);
                Some(if t.clips.iter().any(|c| c.is_midi()) {
                    Rhythm::MidiKick(id)
                } else {
                    Rhythm::AudioKick(id, close)
                })
            }),
        Some("hits") => Some(Rhythm::AudioHits(id)),
        Some(_) => Some(Rhythm::MidiNotes(id)),
        None => mine.first().copied(),
    };
    pick.ok_or(format!("--rhythm {s:?}: that track has no clips to follow"))
}

/// `--pitch`: key, or a track (audio: its roots; MIDI: its chords).
fn pitch_of(p: &Project, target: u32, s: &str) -> Result<Pitch, String> {
    if s.eq_ignore_ascii_case("key") {
        return Ok(Pitch::Key);
    }
    let id = track_id(p, s)?;
    let t = p.track(id).ok_or("no such track")?;
    if t.clips
        .iter()
        .any(|c| matches!(c.data, ClipData::Audio { .. }))
    {
        return Ok(Pitch::Guitar(id));
    }
    if t.clips.iter().any(|c| c.is_midi()) {
        return Ok(Pitch::MidiChords(id));
    }
    let _ = target;
    Err(format!("--pitch {s:?}: that track has no clips"))
}

/// The ranges (beats): `--range A:B`, `--songs`, `--parts`; else the
/// sources' clips from first to last.
fn ranges(p: &Project, a: &Args, tracks: &[u32]) -> Result<Vec<(f64, f64)>, String> {
    let mut v = Vec::new();
    for r in a.all("--range") {
        let bad = || format!("--range {r:?}: BEAT:BEAT");
        let (x, y) = r.split_once(':').ok_or_else(bad)?;
        let (x, y): (f64, f64) = (
            x.trim().parse().map_err(|_| bad())?,
            y.trim().parse().map_err(|_| bad())?,
        );
        if y <= x {
            return Err(format!("--range {r:?}: the end after the start"));
        }
        v.push((x, y));
    }
    let pick =
        |list: &str, what: &str, items: &[(String, f64, f64)]| -> Result<Vec<(f64, f64)>, String> {
            let mut out = Vec::new();
            for w in list.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                let it = match w.parse::<usize>() {
                    Ok(n) if n >= 1 && n <= items.len() => &items[n - 1],
                    _ => items
                        .iter()
                        .find(|x| x.0.eq_ignore_ascii_case(w))
                        .ok_or(format!("no {what} {w:?}"))?,
                };
                out.push((it.1, it.2));
            }
            Ok(out)
        };
    if let Some(s) = a.get("--songs") {
        let items: Vec<(String, f64, f64)> = p
            .songs
            .iter()
            .map(|x| (x.name.clone(), x.start, x.end))
            .collect();
        v.extend(pick(s, "song", &items)?);
    }
    if let Some(s) = a.get("--parts") {
        let mut parts = p.parts.clone();
        parts.sort_by(|a, b| a.start.total_cmp(&b.start));
        let items: Vec<(String, f64, f64)> = parts
            .iter()
            .map(|x| (x.name.clone(), x.start, x.end))
            .collect();
        v.extend(pick(s, "part", &items)?);
    }
    if v.is_empty() {
        let tm = TempoMap::new(&p.time, p.sample_rate);
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for t in p.tracks.iter().filter(|t| tracks.contains(&t.id)) {
            for c in t.clips.iter().filter(|c| !c.mute) {
                lo = lo.min(c.start);
                hi = hi.max(crate::model::clip_end(c, &tm));
            }
        }
        if hi <= lo {
            return Err("which range? (--range BEAT:BEAT, --songs or --parts)".into());
        }
        v.push((lo, hi));
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(v)
}

/// `--chord PART=ROOT` (repeatable): THE KEY's root for a part (AUTO
/// keeps the lane's chords or the tonic).
fn picks(p: &Project, a: &Args) -> Result<Vec<(u32, Option<u8>)>, String> {
    let mut v = Vec::new();
    for c in a.all("--chord") {
        let (part, root) = c
            .split_once('=')
            .ok_or(format!("--chord {c:?}: PART=ROOT"))?;
        let id = p
            .parts
            .iter()
            .find(|x| x.name.eq_ignore_ascii_case(part.trim()))
            .map(|x| x.id)
            .ok_or(format!("--chord {c:?}: no part {:?}", part.trim()))?;
        let r = if root.trim().eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(
                super::parse_chord(root.trim())
                    .ok_or(format!("--chord {c:?}: a note name (E, F#, Bb)"))?
                    .0,
            )
        };
        v.push((id, r));
    }
    Ok(v)
}

/// The settings from the flags (the style's defaults otherwise).
fn settings(a: &Args, style: Style, bass: Bass) -> Result<Settings, String> {
    let mut s = Settings {
        style,
        density: style.density(),
        bass,
        ..Settings::default()
    };
    if let Some(d) = a.pct("--density")? {
        s.density = d;
    }
    if let Some(o) = a.get("--octave") {
        s.octave =
            Octave::parse(o).ok_or(format!("--octave {o:?}: auto, low, mid, high or pops"))?;
    }
    if let Some(f) = a.on_off("--fills")? {
        s.fills = f;
    }
    if let Some(h) = a.pct("--humanize")? {
        s.humanize = h;
    }
    if let Some(x) = a.pct("--strict")? {
        s.strict = x;
    }
    if let Some(k) = a.on_off("--keyswitches")? {
        s.keyswitches = k;
    }
    if let Some(seed) = a.get("--seed") {
        s.seed = seed
            .trim()
            .parse()
            .map_err(|_| format!("--seed {seed:?}: a whole number"))?;
    }
    Ok(s)
}

/// The command (its output, or why not).
pub fn run_text(args: &[String], check_open: bool) -> Result<String, String> {
    let a = Args::parse(args)?;
    let dir = a
        .pos
        .first()
        .map(PathBuf::from)
        .ok_or("which project? (its folder)")?;
    let mut p = crate::project::load(&dir, false)?;
    let target = match a.get("--to") {
        Some(n) => track_id(&p, n)?,
        None => {
            src::target_of(&p, None).ok_or("which bass track? (--to TRACK, an instrument track)")?
        }
    };
    let tt = p.track(target).ok_or("no such track")?.clone();
    if tt.kind != TrackKind::Instrument {
        return Err(format!(
            "--to {:?}: an instrument track (NIRUBASS)",
            tt.name
        ));
    }
    let style = match a.get("--style") {
        Some(s) => Style::parse(s).ok_or(format!(
            "--style {s:?}: follow-kick, double-guitar, doom-hold, eighths-drive, root-fifth, post-rock or walking"
        ))?,
        None => return Err("--style NAME (follow-kick, double-guitar, doom-hold, eighths-drive, root-fifth, post-rock, walking)".into()),
    };
    let rhythm = rhythm_of(&p, target, a.get("--rhythm").unwrap_or("none"))?;
    let pitch = pitch_of(&p, target, a.get("--pitch").ok_or("--pitch TRACK|key")?)?;
    let bass = match a.get("--tuning") {
        Some(t) => Bass::parse(t).ok_or(format!("--tuning {t:?}: E4, E5, B4, B5, F#4 or F#5"))?,
        None => src::bass_of(&tt).unwrap_or_default(),
    };
    let mut s = settings(&a, style, bass)?;
    if a.get("--keyswitches").is_none() {
        s.keyswitches = src::plays_nirubass(&tt);
    }
    let sources: Vec<u32> = [rhythm.track(), pitch.track()]
        .into_iter()
        .flatten()
        .collect();
    let spans = ranges(&p, &a, &sources)?;
    let sens = a.pct("--sensitivity")?.unwrap_or(0.5);
    let picks = picks(&p, &a)?;
    let key = match a.get("--key") {
        Some(k) => {
            Some(super::parse_key(k).ok_or(format!("--key {k:?}: \"E minor\", \"F# phrygian\""))?)
        }
        None => None,
    };
    let apply = a.has("--apply");
    if apply && check_open {
        crate::timingcli::refuse_if_open(&dir)?;
    }
    let found = src::read(&dir, &p, rhythm, pitch, &spans, sens, &mut |_| {})?;
    let line = src::line(&p, &spans, pitch, &found, &s, &picks, key);
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let name = |id: Option<u32>| {
        id.and_then(|i| p.track(i))
            .map(|t| t.name.clone())
            .unwrap_or_else(|| "none".into())
    };
    let mut text = String::new();
    text.push_str(&format!(
        "bass follow: {} on {} ({}), {} {}\n",
        style.name(),
        tt.name,
        bass.name(),
        spans.len(),
        if spans.len() == 1 { "range" } else { "ranges" }
    ));
    for sp in &spans {
        text.push_str(&format!(
            "  range {} to {}\n",
            tm.format(sp.0),
            tm.format(sp.1)
        ));
    }
    text.push_str(&format!(
        "rhythm: {} ({} hits, {} chugs)\n",
        match rhythm {
            Rhythm::None => "none, the style's grid".to_string(),
            _ => name(rhythm.track()),
        },
        found.hits.len(),
        found.hits.iter().filter(|h| h.chug).count()
    ));
    let roots: Vec<&str> = line.chords.iter().map(|c| super::pc_name(c.root)).collect();
    let sure = if line.chords.is_empty() {
        0.0
    } else {
        line.chords.iter().map(|c| c.conf).sum::<f32>() / line.chords.len() as f32
    };
    text.push_str(&format!(
        "pitch: {} ({} chords: {}{}), {:.0} % sure\n",
        match pitch {
            Pitch::Key => "the key".to_string(),
            _ => name(pitch.track()),
        },
        line.chords.len(),
        roots.iter().take(24).copied().collect::<Vec<_>>().join(" "),
        if roots.len() > 24 { " ..." } else { "" },
        sure * 100.0
    ));
    text.push_str(&format!(
        "key: {} ({})\n",
        line.key.name(),
        line.key_from.to_lowercase()
    ));
    let (lo, hi) = bass.range();
    text.push_str(&format!(
        "line: {} notes, the lowest {} (the bass plays {} to {})\n",
        line.count(),
        line.lowest()
            .map(super::key_name)
            .unwrap_or_else(|| "none".into()),
        super::key_name(lo),
        super::key_name(hi)
    ));
    if a.has("--list") {
        for (_, notes) in &line.lines {
            for n in notes {
                let what = super::arts::of_key(n.key())
                    .map(|x| format!("keyswitch {}", super::arts::name(x)))
                    .unwrap_or_else(|| super::key_name(n.key()));
                text.push_str(&format!(
                    "  {}  {:.3} beats  {}  vel {}\n",
                    tm.format(n.start()),
                    n.len(),
                    what,
                    n.vel()
                ));
            }
        }
    }
    if !apply {
        text.push_str("a preview: --apply adds the line as a MIDI clip (the clips under it are muted, not deleted)\n");
        return Ok(text);
    }
    let op = src::apply_op(&p, target, &line);
    crate::ops::apply(&mut p, &op)?;
    crate::timingcli::save_with_version(&dir, &p)?;
    text.push_str("the line is on the track; the project as it was is kept as a version\n");
    Ok(text)
}

/// `nirudaw bass-follow ...`: prints the result, 1 on an error.
pub fn run(args: &[String]) -> i32 {
    match run_text(args, true) {
        Ok(t) => {
            print!("{t}");
            0
        }
        Err(e) => {
            eprintln!("nirudaw: {e}");
            1
        }
    }
}

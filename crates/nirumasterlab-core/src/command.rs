//! The command layer: small, named changes of a project that AI ASSIST's
//! action cards and the MCP server (`nirumasterlab mcp`) make, and that a
//! person could make by hand. Each command is checked against the project
//! first (known tracks, known fields, safe ranges), says in words what it
//! does, and is one undo step in the app.
//!
//! Commands travel as JSON objects with an `op`:
//!
//! ```json
//! {"op": "set_track", "track": 1, "field": "title", "value": "The Hill of Čachtice"}
//! {"op": "add_marker", "track": 1, "at": "1:42.477", "title": "Blood for the Countess"}
//! {"op": "set_deliverables", "formats": ["bandcamp", "vinyl", "cassette"]}
//! ```
//!
//! Tracks are numbered from 1 as the album numbers them: a song that a
//! track marker starts inside a file counts (song 2 of a file holding
//! two songs is track 2, and the next file's first song track 3). Times
//! are seconds ("102.477") or minutes and seconds ("1:42.477").
use crate::easy::{self, Bundle, Target, STYLES};
use crate::params::{self, COUNT, LEVEL_MATCH, LOUDNESS, PARAMS};
use crate::project::{Note, Project, TrackMarker};
use crate::timeline::Lengths;
use niruai::json::Value;

// Not here yet: commands for the five-step flow's steps, versions and
// the client package (they need the app's render and its folder); the
// cards and `change` reach the project's words, order, songs and sound.
/// One change of a project.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// An album field (`ALBUM_FIELDS`).
    SetAlbum { field: String, value: String },
    /// A track's text field (`TRACK_FIELDS`) or number (`TRACK_NUMBERS`).
    SetTrack {
        track: usize,
        field: String,
        value: String,
    },
    /// Move a track to another place (both from 1). A file holding
    /// several songs moves whole, by its first song.
    MoveTrack { from: usize, to: usize },
    /// A new song starts `at` seconds into song `track` (a file holding
    /// two songs): a track marker, so the file is mastered as one piece
    /// and cut on the sample when the files are written. The rest of the
    /// song becomes song `track + 1` (with `title` when given), the songs
    /// after it move up one. `split_track` is read as this too.
    AddMarker {
        track: usize,
        at: f64,
        title: String,
    },
    /// A style by name: its preset and its default target.
    SetStyle { style: String },
    /// The loudness target: LUFS, or a word of the style (Dynamic,
    /// Balanced, Loud).
    SetTarget {
        lufs: Option<f32>,
        word: Option<Target>,
    },
    /// A master parameter by key (`loudness`, `weight`, `dyn_on`, ...);
    /// the macros are parameters too.
    SetParam { key: String, value: f32 },
    /// The deliverables: a bundle key, or formats in words.
    SetDeliverables {
        bundle: Option<Bundle>,
        formats: Vec<String>,
        vinyl_size: Option<u32>,
        vinyl_rpm: Option<u32>,
        tape_kind: Option<String>,
    },
    /// A note for the job (a special request, something to check): for
    /// the album or a track, at a time or not.
    AddNote {
        text: String,
        track: Option<usize>,
        at: Option<f64>,
    },
}

/// Album fields a command may set.
pub const ALBUM_FIELDS: &[&str] = &[
    "title",
    "artist",
    "genre",
    "year",
    "upc",
    "copyright",
    "comment",
    "label",
    "catalog",
    "release_date",
    "publisher",
    "p_line",
];

/// Track text fields a command may set.
pub const TRACK_FIELDS: &[&str] = &[
    "title",
    "artist",
    "composer",
    "lyricist",
    "publisher",
    "isrc",
    "iswc",
    "side",
];

/// The fields of a song a track marker starts (the rest are its file's).
pub const MARKER_FIELDS: &[&str] = &["title", "artist", "composer", "isrc"];

/// Track numbers a command may set, with their ranges.
pub const TRACK_NUMBERS: &[(&str, f64, f64)] = &[
    ("gap", 0.0, 60.0),
    ("crossfade", 0.0, 30.0),
    ("fade_in", 0.0, 60.0),
    ("fade_out", 0.0, 120.0),
    ("offset", -12.0, 12.0),
    ("trim", -24.0, 24.0),
    ("tilt", -6.0, 6.0),
    ("low", -6.0, 6.0),
    ("air", -6.0, 6.0),
];

/// Formats `set_deliverables` knows, in words.
pub const FORMATS: &[&str] = &[
    "bandcamp",
    "digital",
    "streaming",
    "wav",
    "flac",
    "mp3",
    "aac",
    "opus",
    "cd",
    "ddp",
    "vinyl",
    "cassette",
    "tape",
];

/// A time in seconds from "102.477", "1:42.477", "1:02:03" or a number.
pub fn parse_time(v: &Value) -> Option<f64> {
    match v {
        Value::Num(n) => n.is_finite().then_some(*n),
        Value::Str(s) => parse_time_str(s),
        _ => None,
    }
}

pub fn parse_time_str(s: &str) -> Option<f64> {
    let t = s.trim().trim_end_matches('s').trim();
    if t.is_empty() {
        return None;
    }
    let mut total = 0.0f64;
    for part in t.split(':') {
        let x: f64 = part.trim().replace(',', ".").parse().ok()?;
        if !x.is_finite() || x < 0.0 {
            return None;
        }
        total = total * 60.0 + x;
    }
    Some(total)
}

/// A time as the user reads it: "1:42.477" (milliseconds when not whole).
pub fn time_text(s: f64) -> String {
    let s = s.max(0.0);
    let m = (s / 60.0).floor();
    let r = s - m * 60.0;
    if (r - r.round()).abs() < 0.0005 {
        format!("{}:{:02}", m as u64, r.round() as u64)
    } else {
        format!("{}:{:06.3}", m as u64, r)
    }
}

fn str_of(v: &Value, k: &str) -> Option<String> {
    match v.get(k)? {
        Value::Str(s) => Some(s.clone()),
        Value::Num(n) => Some(if n.fract() == 0.0 {
            format!("{}", *n as i64)
        } else {
            format!("{n}")
        }),
        _ => None,
    }
}

fn track_of(v: &Value, k: &str) -> Result<usize, String> {
    let n = v
        .get(k)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("{k} is missing (a track number from 1)"))?;
    if n < 1.0 || n.fract() != 0.0 {
        return Err(format!("{k} must be a track number from 1"));
    }
    Ok(n as usize)
}

fn o(pairs: Vec<(&str, Value)>) -> Value {
    Value::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn s(t: &str) -> Value {
    Value::Str(t.to_string())
}

fn n(x: f64) -> Value {
    Value::Num((x * 1000.0).round() / 1000.0)
}

/// A master parameter by key, if commands may set it (not a listening
/// setting).
pub fn param_index(key: &str) -> Option<usize> {
    let k = key.trim().to_ascii_lowercase();
    let i = PARAMS
        .iter()
        .position(|p| p.key == k || p.name.eq_ignore_ascii_case(key.trim()))?;
    (!params::is_listening(i)).then_some(i)
}

impl Command {
    /// From JSON (`{"op": ...}`). Unknown ops and fields are errors.
    pub fn from_json(v: &Value) -> Result<Command, String> {
        let op = v
            .get("op")
            .and_then(Value::as_str)
            .ok_or("a command needs an op")?;
        Ok(match op {
            "set_album" => Command::SetAlbum {
                field: str_of(v, "field").ok_or("set_album needs a field")?,
                value: str_of(v, "value").unwrap_or_default(),
            },
            "set_track" => Command::SetTrack {
                track: track_of(v, "track")?,
                field: str_of(v, "field").ok_or("set_track needs a field")?,
                value: str_of(v, "value").unwrap_or_default(),
            },
            "move_track" => Command::MoveTrack {
                from: track_of(v, "from")?,
                to: track_of(v, "to")?,
            },
            // A file holding several songs gets track markers; a split
            // (the word a model may use) is one too.
            "add_marker" | "split_track" => Command::AddMarker {
                track: track_of(v, "track")?,
                at: v
                    .get("at")
                    .and_then(parse_time)
                    .ok_or("add_marker needs at (a time)")?,
                title: str_of(v, "title").unwrap_or_default().trim().to_string(),
            },
            "set_style" => Command::SetStyle {
                style: str_of(v, "style").ok_or("set_style needs a style")?,
            },
            "set_target" => {
                let word = str_of(v, "word").map(|w| {
                    Target::parse(&w).ok_or(format!(
                        "{w:?} is not a target word (Dynamic, Balanced, Loud)"
                    ))
                });
                let word = match word {
                    Some(r) => Some(r?),
                    None => None,
                };
                let lufs = v.get("lufs").and_then(Value::as_f64).map(|x| x as f32);
                if word.is_none() && lufs.is_none() {
                    return Err("set_target needs lufs or word".into());
                }
                Command::SetTarget { lufs, word }
            }
            "set_param" | "set_macro" => Command::SetParam {
                key: str_of(v, "key")
                    .or_else(|| str_of(v, "macro"))
                    .ok_or("set_param needs a key")?,
                value: v
                    .get("value")
                    .and_then(Value::as_f64)
                    .ok_or("set_param needs a value")? as f32,
            },
            "set_deliverables" => {
                let bundle = match str_of(v, "bundle") {
                    Some(b) => Some(
                        Bundle::parse(&b.to_lowercase()).ok_or(format!("{b:?} is not a bundle"))?,
                    ),
                    None => None,
                };
                let formats: Vec<String> = v
                    .get("formats")
                    .and_then(Value::as_arr)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|f| f.trim().to_lowercase())
                    .collect();
                if bundle.is_none() && formats.is_empty() {
                    return Err("set_deliverables needs a bundle or formats".into());
                }
                Command::SetDeliverables {
                    bundle,
                    formats,
                    vinyl_size: v
                        .get("vinyl_size")
                        .and_then(Value::as_f64)
                        .map(|x| x as u32),
                    vinyl_rpm: v.get("vinyl_rpm").and_then(Value::as_f64).map(|x| x as u32),
                    tape_kind: str_of(v, "tape_kind"),
                }
            }
            "add_note" => Command::AddNote {
                text: str_of(v, "text").ok_or("add_note needs text")?,
                track: match v.get("track") {
                    Some(Value::Null) | None => None,
                    Some(_) => Some(track_of(v, "track")?),
                },
                at: v.get("at").and_then(parse_time),
            },
            other => return Err(format!("no command {other:?}")),
        })
    }

    /// As JSON (what `from_json` reads back).
    pub fn to_json(&self) -> Value {
        match self {
            Command::SetAlbum { field, value } => o(vec![
                ("op", s("set_album")),
                ("field", s(field)),
                ("value", s(value)),
            ]),
            Command::SetTrack {
                track,
                field,
                value,
            } => o(vec![
                ("op", s("set_track")),
                ("track", Value::Num(*track as f64)),
                ("field", s(field)),
                ("value", s(value)),
            ]),
            Command::MoveTrack { from, to } => o(vec![
                ("op", s("move_track")),
                ("from", Value::Num(*from as f64)),
                ("to", Value::Num(*to as f64)),
            ]),
            Command::AddMarker { track, at, title } => {
                let mut v = vec![
                    ("op", s("add_marker")),
                    ("track", Value::Num(*track as f64)),
                    ("at", n(*at)),
                ];
                if !title.is_empty() {
                    v.push(("title", s(title)));
                }
                o(v)
            }
            Command::SetStyle { style } => o(vec![("op", s("set_style")), ("style", s(style))]),
            Command::SetTarget { lufs, word } => {
                let mut v = vec![("op", s("set_target"))];
                if let Some(l) = lufs {
                    v.push(("lufs", n(*l as f64)));
                }
                if let Some(w) = word {
                    v.push(("word", s(w.name())));
                }
                o(v)
            }
            Command::SetParam { key, value } => o(vec![
                ("op", s("set_param")),
                ("key", s(key)),
                ("value", n(*value as f64)),
            ]),
            Command::SetDeliverables {
                bundle,
                formats,
                vinyl_size,
                vinyl_rpm,
                tape_kind,
            } => {
                let mut v = vec![("op", s("set_deliverables"))];
                if let Some(b) = bundle {
                    v.push(("bundle", s(b.key())));
                }
                if !formats.is_empty() {
                    v.push((
                        "formats",
                        Value::Arr(formats.iter().map(|f| s(f)).collect()),
                    ));
                }
                if let Some(x) = vinyl_size {
                    v.push(("vinyl_size", Value::Num(*x as f64)));
                }
                if let Some(x) = vinyl_rpm {
                    v.push(("vinyl_rpm", Value::Num(*x as f64)));
                }
                if let Some(x) = tape_kind {
                    v.push(("tape_kind", s(x)));
                }
                o(v)
            }
            Command::AddNote { text, track, at } => {
                let mut v = vec![("op", s("add_note")), ("text", s(text))];
                if let Some(t) = track {
                    v.push(("track", Value::Num(*t as f64)));
                }
                if let Some(a) = at {
                    v.push(("at", n(*a)));
                }
                o(v)
            }
        }
    }

    /// Whether it changes the sound (the master's values): the app makes
    /// it a sound step (and offers A/B on its card).
    pub fn is_sound(&self) -> bool {
        matches!(
            self,
            Command::SetStyle { .. } | Command::SetTarget { .. } | Command::SetParam { .. }
        )
    }

    /// The factory preset it loads first (a style), for the app.
    pub fn preset(&self) -> Option<&'static str> {
        match self {
            Command::SetStyle { style } => easy::style_index(style).map(|i| STYLES[i].preset),
            _ => None,
        }
    }

    /// Whether it fits the project now: an error a user can read when it
    /// does not (a track that is not there, an unknown field, a value out
    /// of range). Nothing is changed.
    pub fn check(&self, p: &Project) -> Result<(), String> {
        let songs = p.songs();
        // Song `t` (from 1) as (track index, song in it).
        let track = |t: usize| -> Result<(usize, usize), String> {
            songs
                .get(t.wrapping_sub(1))
                .copied()
                .ok_or_else(|| format!("there is no track {t} (the album has {})", songs.len()))
        };
        match self {
            Command::SetAlbum { field, value } => {
                if !ALBUM_FIELDS.contains(&field.as_str()) {
                    return Err(format!("{field:?} is not an album field"));
                }
                if value.chars().count() > 400 {
                    return Err("the text is too long".into());
                }
            }
            Command::SetTrack {
                track: t,
                field,
                value,
            } => {
                let (i, k) = track(*t)?;
                if k > 0 && !MARKER_FIELDS.contains(&field.as_str()) {
                    return Err(format!(
                        "track {t} starts inside track {}'s file (a song start): its {field} is that track's",
                        p.song_number(i, 0)
                    ));
                }
                if let Some((_, lo, hi)) = TRACK_NUMBERS.iter().find(|x| x.0 == field) {
                    let v: f64 = value
                        .trim()
                        .parse()
                        .map_err(|_| format!("{field} needs a number"))?;
                    if !(v >= *lo && v <= *hi) {
                        return Err(format!("{field} must be from {lo} to {hi}"));
                    }
                } else if !TRACK_FIELDS.contains(&field.as_str()) {
                    return Err(format!("{field:?} is not a track field"));
                } else if value.chars().count() > 400 {
                    return Err("the text is too long".into());
                }
            }
            Command::MoveTrack { from, to } => {
                for n in [*from, *to] {
                    let (i, k) = track(n)?;
                    if k > 0 {
                        return Err(format!(
                            "track {n} starts inside a file (a song start): the file moves whole, as track {}",
                            p.song_number(i, 0)
                        ));
                    }
                }
            }
            Command::AddMarker { track: t, at, .. } => {
                let (i, k) = track(*t)?;
                let tr = &p.tracks[i];
                if !at.is_finite() || *at < 0.5 {
                    return Err("a new song needs at least half a second before it".into());
                }
                let abs = song_base(p, i, k) + at;
                if tr.markers.iter().any(|m| (m.at - abs).abs() < 0.5) {
                    return Err(format!(
                        "a song already starts at {} in track {t}",
                        time_text(*at)
                    ));
                }
                let end =
                    tr.markers.get(k).map(|m| m.at).or_else(|| {
                        (tr.end > 0.0 && tr.clips.is_empty()).then_some(tr.end - tr.start)
                    });
                if end.is_some_and(|e| abs > e - 0.5) {
                    return Err(format!("{} is past the end of track {t}", time_text(*at)));
                }
            }
            Command::SetStyle { style } => {
                easy::style_index(style).ok_or_else(|| format!("{style:?} is not a style"))?;
            }
            Command::SetTarget { lufs, .. } => {
                if let Some(l) = lufs {
                    let pi = &PARAMS[LOUDNESS];
                    if !(*l >= pi.min && *l <= pi.max) {
                        return Err(format!(
                            "a target must be from {} to {} LUFS",
                            pi.min, pi.max
                        ));
                    }
                }
            }
            Command::SetParam { key, value } => {
                let i = param_index(key).ok_or_else(|| format!("{key:?} is not a setting"))?;
                let pi = &PARAMS[i];
                if !value.is_finite() || *value < pi.min || *value > pi.max {
                    return Err(format!("{} must be from {} to {}", pi.name, pi.min, pi.max));
                }
            }
            Command::SetDeliverables {
                formats,
                vinyl_size,
                vinyl_rpm,
                tape_kind,
                ..
            } => {
                for f in formats {
                    if !FORMATS.contains(&f.as_str()) {
                        return Err(format!("{f:?} is not a format ({})", FORMATS.join(", ")));
                    }
                }
                if vinyl_size.is_some_and(|x| ![7, 10, 12].contains(&x)) {
                    return Err("vinyl is 7, 10 or 12 inch".into());
                }
                if vinyl_rpm.is_some_and(|x| ![33, 45].contains(&x)) {
                    return Err("vinyl is 33 or 45 rpm".into());
                }
                if let Some(k) = tape_kind {
                    if !crate::deliver::TAPE_KINDS.contains(&k.as_str()) {
                        return Err(format!(
                            "{k:?} is not a tape ({})",
                            crate::deliver::TAPE_KINDS.join(", ")
                        ));
                    }
                }
            }
            Command::AddNote { text, track: t, .. } => {
                if let Some(t) = t {
                    track(*t)?;
                }
                if text.trim().is_empty() {
                    return Err("the note is empty".into());
                }
            }
        }
        Ok(())
    }

    /// The change in words (the card and the undo step).
    pub fn describe(&self, p: &Project) -> String {
        let songs = p.songs();
        let name = |t: usize| {
            songs
                .get(t.wrapping_sub(1))
                .map(|&(i, k)| {
                    let tr = &p.tracks[i];
                    if k == 0 {
                        tr.title.clone()
                    } else {
                        tr.markers[k - 1].title.clone()
                    }
                })
                .filter(|x| !x.is_empty())
                .map(|x| format!("track {t} ({x})"))
                .unwrap_or_else(|| format!("track {t}"))
        };
        match self {
            Command::SetAlbum { field, value } => {
                format!("Album {}: {value}", field.replace('_', " "))
            }
            Command::SetTrack {
                track,
                field,
                value,
            } => format!("Track {track} {}: {value}", field.replace('_', " ")),
            Command::MoveTrack { from, to } => format!("Move {} to place {to}", name(*from)),
            Command::AddMarker { track, at, title } => {
                let mut w = format!("A song starts at {} in {}", time_text(*at), name(*track));
                if !title.is_empty() {
                    w.push_str(&format!(": {title}"));
                }
                w
            }
            Command::SetStyle { style } => format!("Style {style}"),
            Command::SetTarget { lufs, word } => match (lufs, word) {
                (Some(l), _) => format!("Target {l:.1} LUFS"),
                (None, Some(w)) => format!("Target {}", w.name()),
                _ => "Target".into(),
            },
            Command::SetParam { key, value } => match param_index(key) {
                Some(i) => format!("{} {}", PARAMS[i].name, PARAMS[i].format(*value)),
                None => format!("{key} {value}"),
            },
            Command::SetDeliverables {
                bundle, formats, ..
            } => match bundle {
                Some(b) => format!("Deliverables: {}", b.name()),
                None => format!("Deliverables: {}", formats.join(", ")),
            },
            Command::AddNote { text, track, at } => {
                let mut w = String::from("Note");
                if let Some(t) = track {
                    w.push_str(&format!(" on {}", name(*t)));
                }
                if let Some(a) = at {
                    w.push_str(&format!(" at {}", time_text(*a)));
                }
                format!("{w}: {text}")
            }
        }
    }

    /// Make the change (after [`check`](Command::check)); returns what was
    /// done in words. `lens`: the clip and file lengths (for a split).
    pub fn apply(&self, p: &mut Project, lens: &Lengths) -> Result<String, String> {
        self.check(p)?;
        let said = self.describe(p);
        match self {
            Command::SetAlbum { field, value } => {
                let a = &mut p.album;
                let v = value.trim().to_string();
                match field.as_str() {
                    "title" => a.title = v,
                    "artist" => a.artist = v,
                    "genre" => a.genre = v,
                    "year" => a.year = v,
                    "upc" => a.upc = v,
                    "copyright" => a.copyright = v,
                    "comment" => a.comment = v,
                    "label" => a.label = v,
                    "catalog" => a.catalog = v,
                    "release_date" => a.release_date = v,
                    "publisher" => a.publisher = v,
                    _ => a.p_line = v,
                }
            }
            Command::SetTrack {
                track,
                field,
                value,
            } => {
                let (i, k) = p.songs()[track - 1];
                let v = value.trim().to_string();
                if k > 0 {
                    // A song a track marker starts: its own words.
                    let m = &mut p.tracks[i].markers[k - 1];
                    match field.as_str() {
                        "title" => m.title = v,
                        "artist" => m.artist = v,
                        "composer" => m.composer = v,
                        _ => m.isrc = v.to_uppercase().replace('-', ""),
                    }
                    return Ok(said);
                }
                let t = &mut p.tracks[i];
                let x: f64 = v.parse().unwrap_or(0.0);
                match field.as_str() {
                    "title" => t.title = v,
                    "artist" => t.artist = v,
                    "composer" => t.composer = v,
                    "lyricist" => t.lyricist = v,
                    "publisher" => t.publisher = v,
                    "isrc" => t.isrc = v.to_uppercase().replace('-', ""),
                    "iswc" => t.iswc = v,
                    "side" => t.side = v.to_uppercase(),
                    "gap" => t.gap = x,
                    "crossfade" => t.crossfade = x,
                    "fade_in" => t.fade_in = x,
                    "fade_out" => t.fade_out = x,
                    "offset" => t.offset = x as f32,
                    "trim" => t.trim = x as f32,
                    "tilt" => t.tilt = x as f32,
                    "low" => t.low = x as f32,
                    _ => t.air = x as f32,
                }
            }
            Command::MoveTrack { from, to } => {
                let songs = p.songs();
                let (a, b) = (songs[from - 1].0, songs[to - 1].0);
                let t = p.tracks.remove(a);
                p.tracks.insert(b, t);
            }
            Command::AddMarker { track, at, title } => {
                add_marker(p, lens, track - 1, *at, title)?;
            }
            Command::SetStyle { style } => {
                let k = easy::style_index(style).unwrap_or(0);
                let st = &STYLES[k];
                if let Some(pr) = crate::presets::factory()
                    .into_iter()
                    .find(|x| x.name == st.preset)
                {
                    for (i, v) in pr.values.iter().enumerate().take(COUNT) {
                        if !PARAMS[i].keep {
                            p.master[i] = *v;
                        }
                    }
                    p.preset = st.preset.to_string();
                }
                p.master[LOUDNESS] = st.lufs_of(st.default);
                p.master[LEVEL_MATCH] = if st.album_dynamics { 1.0 } else { 0.0 };
                p.style = st.category.to_string();
            }
            Command::SetTarget { lufs, word } => {
                let v = match (lufs, word) {
                    (Some(l), _) => *l,
                    (None, Some(w)) => {
                        let k = crate::readiness::style_of(p)
                            .unwrap_or_else(|| easy::style_index("Transparent").unwrap_or(0));
                        STYLES[k].lufs_of(*w)
                    }
                    _ => p.master[LOUDNESS],
                };
                p.master[LOUDNESS] = PARAMS[LOUDNESS].sanitize(v);
            }
            Command::SetParam { key, value } => {
                let i = param_index(key).unwrap_or(LOUDNESS);
                p.master[i] = PARAMS[i].sanitize(*value);
            }
            Command::SetDeliverables {
                bundle,
                formats,
                vinyl_size,
                vinyl_rpm,
                tape_kind,
            } => {
                let d = &mut p.deliver;
                if let Some(b) = bundle {
                    b.apply(d);
                }
                if !formats.is_empty() {
                    set_formats(d, formats);
                }
                if let Some(x) = vinyl_size {
                    d.vinyl_size = *x;
                }
                if let Some(x) = vinyl_rpm {
                    d.vinyl_rpm = *x;
                }
                if let Some(x) = tape_kind {
                    d.tape_kind = x.clone();
                }
            }
            // A note's track is the album's song number, as the client's
            // feedback counts them.
            Command::AddNote { text, track, at } => p.notes.push(Note {
                text: text.trim().to_string(),
                track: track.unwrap_or(0),
                start: *at,
                source: "AI ASSIST".into(),
                ..Default::default()
            }),
        }
        Ok(said)
    }
}

/// Formats in words to deliverables (the others off): "bandcamp" is
/// 24-bit WAV, FLAC and MP3 with the streaming check, "cassette" a C60
/// unless the tape is set, "vinyl" a 12-inch LP unless set.
pub fn set_formats(d: &mut crate::project::Deliver, formats: &[String]) {
    let has = |k: &str| formats.iter().any(|f| f == k);
    let bandcamp = has("bandcamp") || has("digital");
    d.digital = bandcamp || has("streaming") || has("wav") || has("flac") || has("mp3");
    if d.digital {
        d.digital_bits = 24;
        d.wav = bandcamp || has("streaming") || has("wav");
        d.flac = bandcamp || has("flac");
        d.mp3 = bandcamp || has("mp3");
        if d.mp3_mode.is_empty() {
            d.mp3_mode = "V0".into();
        }
        d.adm_report = bandcamp || has("streaming");
    } else {
        d.adm_report = false;
    }
    d.cd = has("cd") || has("ddp");
    if d.cd {
        d.ddp = true;
        d.cue = true;
        d.cd_text = true;
        d.plant_docs = true;
    }
    let vinyl = has("vinyl");
    if vinyl && !d.vinyl {
        d.vinyl_size = 12;
        d.vinyl_rpm = 33;
    }
    d.vinyl = vinyl;
    let tape = has("cassette") || has("tape");
    if tape && !d.tape {
        d.tape_kind = "C60".into();
        d.tape_tones = true;
    }
    d.tape = tape;
    d.aac = has("aac");
    d.opus = has("opus");
}

/// Where song `k` of track `i` starts in the track (seconds after the
/// track's start; 0 for its first song).
pub fn song_base(p: &Project, i: usize, k: usize) -> f64 {
    match k {
        0 => 0.0,
        _ => p.tracks[i].markers[k - 1].at,
    }
}

/// A new song starts `at` seconds into song `n` (0 based, album order):
/// a track marker in the song's track, so the file stays one piece for
/// the master and is cut on the sample when the files are written (the
/// songs join back bit for bit). The new song gets `title`.
pub fn add_marker(
    p: &mut Project,
    lens: &Lengths,
    n: usize,
    at: f64,
    title: &str,
) -> Result<(), String> {
    let (i, k) = *p.songs().get(n).ok_or("no such track")?;
    let abs = song_base(p, i, k) + at;
    let lay = crate::timeline::layout(p, lens);
    let x = lay.tracks.get(i).ok_or("no such track")?.start + abs;
    let (ti, m) = crate::timeline::add_track_marker(p, lens, x)
        .filter(|(ti, _)| *ti == i)
        .ok_or_else(|| {
            format!(
                "a song cannot start at {}: too near the file's ends or another song",
                time_text(at)
            )
        })?;
    p.tracks[ti].markers[m] = TrackMarker {
        title: title.to_string(),
        ..p.tracks[ti].markers[m].clone()
    };
    Ok(())
}

/// A list of commands from JSON (an array, or one object).
pub fn list_from_json(v: &Value) -> Vec<Result<Command, String>> {
    match v {
        Value::Arr(a) => a.iter().map(Command::from_json).collect(),
        Value::Obj(_) => vec![Command::from_json(v)],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Track;
    use niruai::json;

    fn album() -> Project {
        let mut p = Project::default();
        for f in ["Funeral Curse 1.wav", "Funeral Curse 2.wav"] {
            p.tracks.push(Track {
                file: f.into(),
                gap: 2.0,
                ..Default::default()
            });
        }
        p
    }

    fn lens(p: &Project) -> Lengths {
        Lengths::from_files(p, p.tracks.iter().map(|_| vec![240.0]).collect())
    }

    #[test]
    fn times_read_and_print() {
        assert_eq!(parse_time_str("1:42.477"), Some(102.477));
        assert_eq!(parse_time_str("0:24"), Some(24.0));
        assert_eq!(parse_time_str("102,5"), Some(102.5));
        assert_eq!(parse_time_str("1:02:03"), Some(3723.0));
        assert_eq!(parse_time_str("12s"), Some(12.0));
        assert_eq!(parse_time_str("x"), None);
        assert_eq!(parse_time_str("-3"), None);
        assert_eq!(time_text(102.477), "1:42.477");
        assert_eq!(time_text(60.95), "1:00.950");
        assert_eq!(time_text(24.0), "0:24");
    }

    #[test]
    fn every_command_round_trips_through_json() {
        let all = vec![
            Command::SetAlbum {
                field: "artist".into(),
                value: "Funeral Curse".into(),
            },
            Command::SetTrack {
                track: 1,
                field: "title".into(),
                value: "The Hill of Čachtice".into(),
            },
            Command::MoveTrack { from: 2, to: 1 },
            Command::AddMarker {
                track: 1,
                at: 102.477,
                title: "Blood for the Countess".into(),
            },
            Command::AddMarker {
                track: 3,
                at: 60.95,
                title: String::new(),
            },
            Command::SetStyle {
                style: "Black Metal".into(),
            },
            Command::SetTarget {
                lufs: Some(-11.5),
                word: None,
            },
            Command::SetTarget {
                lufs: None,
                word: Some(Target::Loud),
            },
            Command::SetParam {
                key: "weight".into(),
                value: -12.0,
            },
            Command::SetDeliverables {
                bundle: None,
                formats: vec!["bandcamp".into(), "vinyl".into(), "cassette".into()],
                vinyl_size: Some(12),
                vinyl_rpm: Some(33),
                tape_kind: Some("C60".into()),
            },
            Command::SetDeliverables {
                bundle: Some(Bundle::CdDdp),
                formats: Vec::new(),
                vinyl_size: None,
                vinyl_rpm: None,
                tape_kind: None,
            },
            Command::AddNote {
                text: "Add church bells".into(),
                track: Some(1),
                at: Some(24.0),
            },
        ];
        for c in all {
            let text = c.to_json().to_json();
            let back = Command::from_json(&json::parse(&text).unwrap()).unwrap();
            assert_eq!(back, c, "{text}");
        }
        // Times as text, numbers as text, the macro spelling.
        let c = Command::from_json(
            &json::parse(r#"{"op":"add_marker","track":"2","at":"1:00.950"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(
            c,
            Command::AddMarker {
                track: 2,
                at: 60.95,
                title: String::new(),
            }
        );
        // A split is a song start too.
        let c = Command::from_json(
            &json::parse(r#"{"op":"split_track","track":1,"at":"1:42.477"}"#).unwrap(),
        )
        .unwrap();
        assert!(matches!(c, Command::AddMarker { track: 1, .. }));
        let c = Command::from_json(
            &json::parse(r#"{"op":"set_macro","macro":"Weight","value":"-10"}"#).unwrap(),
        )
        .unwrap();
        assert!(c.check(&album()).is_ok());
        for bad in [
            r#"{"op":"rm_rf"}"#,
            r#"{"op":"set_track","track":0,"field":"title"}"#,
            r#"{"op":"set_target"}"#,
            r#"{"op":"set_target","word":"Huge"}"#,
            r#"{}"#,
        ] {
            assert!(
                Command::from_json(&json::parse(bad).unwrap()).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn checks_refuse_what_does_not_fit() {
        let p = album();
        let bad = [
            Command::SetTrack {
                track: 3,
                field: "title".into(),
                value: "x".into(),
            },
            Command::SetTrack {
                track: 1,
                field: "file".into(),
                value: "/etc/passwd".into(),
            },
            Command::SetTrack {
                track: 1,
                field: "gap".into(),
                value: "600".into(),
            },
            Command::SetAlbum {
                field: "path".into(),
                value: "x".into(),
            },
            Command::SetParam {
                key: "weight".into(),
                value: 900.0,
            },
            // Listening settings are not the sound.
            Command::SetParam {
                key: "preview".into(),
                value: 1.0,
            },
            Command::SetStyle {
                style: "Polka".into(),
            },
            Command::SetDeliverables {
                bundle: None,
                formats: vec!["8-track".into()],
                vinyl_size: None,
                vinyl_rpm: None,
                tape_kind: None,
            },
            Command::AddMarker {
                track: 1,
                at: 0.2,
                title: String::new(),
            },
            Command::AddMarker {
                track: 1,
                at: 239.9,
                title: String::new(),
            },
            Command::AddMarker {
                track: 3,
                at: 10.0,
                title: String::new(),
            },
        ];
        for c in bad {
            let mut q = p.clone();
            assert!(c.apply(&mut q, &lens(&p)).is_err(), "{c:?}");
            assert_eq!(q, p, "a refused command changes nothing");
        }
    }

    #[test]
    fn commands_change_the_project() {
        let mut p = album();
        let l = lens(&p);
        Command::SetTrack {
            track: 2,
            field: "title".into(),
            value: "Nacht und Nebel".into(),
        }
        .apply(&mut p, &l)
        .unwrap();
        assert_eq!(p.tracks[1].title, "Nacht und Nebel");
        Command::MoveTrack { from: 2, to: 1 }
            .apply(&mut p, &l)
            .unwrap();
        assert_eq!(p.tracks[0].title, "Nacht und Nebel");
        Command::SetStyle {
            style: "Black Metal".into(),
        }
        .apply(&mut p, &l)
        .unwrap();
        assert_eq!(p.preset, "Second Wave Frost");
        assert_eq!(p.style, "Black Metal");
        assert_eq!(p.master[LOUDNESS], -11.0);
        Command::SetTarget {
            lufs: None,
            word: Some(Target::Loud),
        }
        .apply(&mut p, &l)
        .unwrap();
        assert_eq!(p.master[LOUDNESS], -9.5);
        let said = Command::SetDeliverables {
            bundle: None,
            formats: vec!["bandcamp".into(), "vinyl".into(), "cassette".into()],
            vinyl_size: None,
            vinyl_rpm: None,
            tape_kind: None,
        }
        .apply(&mut p, &l)
        .unwrap();
        assert!(said.contains("bandcamp"));
        let d = &p.deliver;
        assert!(d.digital && d.wav && d.flac && d.mp3 && d.vinyl && d.tape && !d.cd);
        assert_eq!(
            (d.vinyl_size, d.vinyl_rpm, d.tape_kind.as_str()),
            (12, 33, "C60")
        );
        Command::AddNote {
            text: "Church bells at 0:24".into(),
            track: Some(1),
            at: Some(24.0),
        }
        .apply(&mut p, &l)
        .unwrap();
        assert_eq!(p.notes.len(), 1);
        assert_eq!(p.notes[0].track, 1);
    }

    #[test]
    fn add_marker_starts_a_song_inside_a_file() {
        // Two files of 240 s; the first holds two songs.
        let mut p = album();
        let l = lens(&p);
        let said = Command::AddMarker {
            track: 1,
            at: 102.477,
            title: "Blood for the Countess".into(),
        }
        .apply(&mut p, &l)
        .unwrap();
        assert!(said.contains("1:42.477"), "{said}");
        // No new track: a marker, the file stays one piece.
        assert_eq!(p.tracks.len(), 2);
        assert_eq!(p.tracks[0].markers.len(), 1);
        assert!((p.tracks[0].markers[0].at - 102.477).abs() < 1e-9);
        assert_eq!(p.tracks[0].markers[0].title, "Blood for the Countess");
        assert_eq!(p.songs().len(), 3);
        // The numbers count songs: track 3 is the second file now.
        Command::SetTrack {
            track: 3,
            field: "title".into(),
            value: "Nacht und Nebel".into(),
        }
        .apply(&mut p, &l)
        .unwrap();
        assert_eq!(p.tracks[1].title, "Nacht und Nebel");
        // Track 2's words are the marker's; its gap is its file's.
        Command::SetTrack {
            track: 2,
            field: "isrc".into(),
            value: "se-abc-26-00002".into(),
        }
        .apply(&mut p, &l)
        .unwrap();
        assert_eq!(p.tracks[0].markers[0].isrc, "SEABC2600002");
        let gap = Command::SetTrack {
            track: 2,
            field: "gap".into(),
            value: "1".into(),
        };
        assert!(gap.check(&p).is_err());
        // A time in song 2 counts from its start; songs after move up.
        Command::AddMarker {
            track: 2,
            at: 30.0,
            title: "The Black Mist".into(),
        }
        .apply(&mut p, &l)
        .unwrap();
        assert!((p.tracks[0].markers[1].at - 132.477).abs() < 1e-9);
        assert_eq!(p.tracks[0].song_title(2), "The Black Mist");
        assert_eq!(p.songs().len(), 4);
        // On another song start, or a song moved by a song start: no.
        let mut q = p.clone();
        assert!(Command::AddMarker {
            track: 2,
            at: 30.2,
            title: String::new()
        }
        .apply(&mut q, &l)
        .is_err());
        assert!(Command::MoveTrack { from: 2, to: 1 }.check(&p).is_err());
        Command::MoveTrack { from: 4, to: 1 }
            .apply(&mut p, &l)
            .unwrap();
        assert_eq!(p.tracks[0].title, "Nacht und Nebel");
        assert_eq!(p.tracks[1].markers.len(), 2, "the file moved whole");
        // Notes by song number.
        Command::AddNote {
            text: "Bells".into(),
            track: Some(4),
            at: Some(3.0),
        }
        .apply(&mut p, &l)
        .unwrap();
        assert_eq!(p.notes[0].track, 4);
        assert_eq!(p.notes[0].start, Some(3.0));
        assert!(Command::AddNote {
            text: "x".into(),
            track: Some(5),
            at: None
        }
        .check(&p)
        .is_err());
    }

    #[test]
    fn a_marker_from_a_command_plays_back_seamlessly() {
        // A file holding two songs, a song start at 1.25 s: the songs
        // give back every sample of the master of the file, in order,
        // nothing doubled or lost (no click can come from the edit).
        let dir = std::env::temp_dir().join(format!("nmlab-cmd-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let (l, r) = crate::presets::test_mix(44100.0, 3.0);
        let f = dir.join("two songs.wav");
        crate::wav::write_file(
            &f,
            44100,
            &[&l, &r],
            crate::wav::SampleFormat::Float32,
            &Default::default(),
        )
        .unwrap();
        let mut p = Project::default();
        p.tracks.push(Track {
            file: f.to_string_lossy().to_string(),
            gap: 2.0,
            fade_out: 1.0,
            ..Default::default()
        });
        let lens = Lengths::from_files(&p, vec![vec![l.len() as f64 / 44100.0]]);
        Command::AddMarker {
            track: 1,
            at: 1.25,
            title: "Two".into(),
        }
        .apply(&mut p, &lens)
        .unwrap();
        assert_eq!(p.tracks.len(), 1, "one file, one track");
        assert_eq!(p.tracks[0].fade_out, 1.0, "the album's end keeps its fade");
        let songs = p.by_song();
        assert_eq!(songs.tracks.len(), 2);
        assert_eq!(songs.tracks[1].gap, 0.0);
        assert_eq!(songs.tracks[0].fade_out, 0.0, "no fade at the song start");
        assert_eq!(songs.tracks[1].title, "Two");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! The privacy gate: the one function that turns a project into what may
//! leave the machine ([`outgoing`]). Numbers always: the track list with
//! times, each track's loudness, range, peaks and tonal balance, its rows
//! over time and its problem spots, the master's settings, the
//! deliverables and the checks. Track, album and artist names only when
//! the user allows names (else "track 3"). Text the user typed or pasted
//! goes as it is, and the preview shows it. Audio never: no file, no
//! excerpt, no samples.
use super::measure::{Profile, BANDS};
use crate::analysis::Analysis;
use crate::command::time_text;
use crate::params::{COUNT, PARAMS};
use crate::project::Project;
use niruai::json::Value;

/// What the gate gets.
pub struct Input<'a> {
    pub project: &'a Project,
    /// The master's values (the app's knobs; the project's when headless).
    pub master: &'a [f32],
    /// Each track's length on the timeline (seconds).
    pub lengths: Vec<f64>,
    /// Each track's mix and master measurement, when there is one.
    pub mixes: Vec<Option<&'a Analysis>>,
    pub masters: Vec<Option<&'a Analysis>>,
    /// Each track's rows and spots (of the master when measured, else the
    /// mix), when there are some.
    pub profiles: Vec<Option<&'a Profile>>,
    /// The checks in words ("CD: CHECK: ...").
    pub checks: Vec<String>,
    /// Names may be sent.
    pub names: bool,
}

/// What a request would send, for the "what will be sent" preview.
#[derive(Clone, Debug, PartialEq)]
pub struct Outgoing {
    /// The project data (JSON text).
    pub text: String,
    pub bytes: usize,
    /// One line for the preview: size and what is in it.
    pub summary: String,
}

fn o(pairs: Vec<(&str, Value)>) -> Value {
    Value::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn s(t: &str) -> Value {
    Value::Str(t.to_string())
}

/// A number rounded for the wire (one decimal: enough, and short).
fn n1(x: f64) -> Value {
    if x.is_finite() {
        Value::Num((x * 10.0).round() / 10.0)
    } else {
        Value::Null
    }
}

fn n3(x: f64) -> Value {
    if x.is_finite() {
        Value::Num((x * 1000.0).round() / 1000.0)
    } else {
        Value::Null
    }
}

fn analysis(a: &Analysis) -> Value {
    let f = crate::suggest::features(a);
    o(vec![
        ("lufs", n1(a.integrated as f64)),
        ("lra_lu", n1(a.lra as f64)),
        ("true_peak_dbtp", n1(a.true_peak as f64)),
        ("plr_db", n1(a.plr as f64)),
        (
            "correlation",
            Value::Num((a.correlation as f64 * 100.0).round() / 100.0),
        ),
        ("low_vs_modern_db", n1(f.low_db as f64)),
        ("top_vs_modern_db", n1(f.high_db as f64)),
        ("mud_db", n1(f.mud_db as f64)),
        ("side_below_150hz_db", n1(a.low_side_db as f64)),
        ("clipped_samples", Value::Num(a.clipped_samples as f64)),
    ])
}

fn profile(p: &Profile) -> (Value, Value) {
    let rows = p
        .rows
        .iter()
        .map(|r| {
            let mut v = vec![n1(r.at), n1(r.level_db as f64)];
            v.extend(r.bands.iter().map(|b| n1(*b as f64)));
            Value::Arr(v)
        })
        .collect();
    let spots = p
        .spots
        .iter()
        .map(|x| {
            let mut v = vec![
                ("kind", s(&x.kind)),
                ("from", s(&time_text(x.from))),
                ("to", s(&time_text(x.to))),
                ("by_db", n1(x.by_db as f64)),
            ];
            if !x.what.is_empty() {
                v.push(("what", s(&x.what)));
            }
            o(v)
        })
        .collect();
    (Value::Arr(rows), Value::Arr(spots))
}

/// Replace track and album names in a text by numbers (names not allowed).
pub fn scrub(text: &str, p: &Project) -> String {
    let mut t = text.to_string();
    let mut names: Vec<(String, String)> = p
        .tracks
        .iter()
        .enumerate()
        .map(|(i, tr)| (tr.title.clone(), format!("track {}", i + 1)))
        .chain([
            (p.album.title.clone(), "the album".into()),
            (p.album.artist.clone(), "the artist".into()),
        ])
        .filter(|(n, _)| n.trim().chars().count() >= 2)
        .collect();
    // Longest first: a title that holds another is replaced whole.
    names.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    for (n, r) in names {
        t = t.replace(&n, &r);
    }
    t
}

/// The data a request carries.
pub fn outgoing(inp: &Input) -> Outgoing {
    let p = inp.project;
    let names = inp.names;
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            // The album numbers count songs: a track marker starts one
            // inside the file (the commands use these numbers).
            let mut v = vec![
                ("track", Value::Num(p.song_number(i, 0) as f64)),
                ("seconds", n3(inp.lengths.get(i).copied().unwrap_or(0.0))),
                ("starts_in_file_at", n3(t.start)),
                ("gap_before_s", n1(t.gap)),
                ("fade_in_s", n1(t.fade_in)),
                ("fade_out_s", n1(t.fade_out)),
                ("level_offset_lu", n1(t.offset as f64)),
                ("clips", Value::Num((1 + t.clips.len()) as f64)),
            ];
            // Which tracks come from the same file (a file of two songs).
            let same = p
                .tracks
                .iter()
                .position(|x| x.file == t.file)
                .filter(|k| *k != i);
            if let Some(k) = same {
                v.push(("same_file_as_track", Value::Num(p.song_number(k, 0) as f64)));
            }
            if !t.markers.is_empty() {
                let songs: Vec<Value> = t
                    .markers
                    .iter()
                    .enumerate()
                    .map(|(k, m)| {
                        let mut w = vec![
                            ("track", Value::Num(p.song_number(i, k + 1) as f64)),
                            ("starts_in_track_at", n3(m.at)),
                        ];
                        if names {
                            w.push(("title", s(&m.title)));
                        } else {
                            w.push(("has_title", Value::Bool(!m.title.trim().is_empty())));
                        }
                        o(w)
                    })
                    .collect();
                v.push(("songs_inside", Value::Arr(songs)));
            }
            if names {
                v.push(("title", s(&t.title)));
                if !t.artist.is_empty() {
                    v.push(("artist", s(&t.artist)));
                }
                let file = std::path::Path::new(&t.file)
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default();
                v.push(("file", s(&file)));
            } else {
                v.push(("has_title", Value::Bool(!t.title.trim().is_empty())));
            }
            if let Some(a) = inp.mixes.get(i).copied().flatten() {
                v.push(("mix", analysis(a)));
            }
            if let Some(a) = inp.masters.get(i).copied().flatten() {
                v.push(("master", analysis(a)));
            }
            if let Some(pr) = inp.profiles.get(i).copied().flatten() {
                let (rows, spots) = profile(pr);
                v.push(("row_seconds", n1(pr.step)));
                v.push(("rows", rows));
                v.push(("spots", spots));
            }
            o(v)
        })
        .collect();
    let macros: Vec<(String, Value)> = PARAMS
        .iter()
        .enumerate()
        .take(COUNT)
        .filter(|(i, _)| *i <= crate::params::TAPE)
        .map(|(i, pi)| {
            (
                pi.key.to_string(),
                n1(inp.master.get(i).copied().unwrap_or(pi.default) as f64),
            )
        })
        .collect();
    let d = &p.deliver;
    let mut formats = Vec::new();
    if d.digital {
        formats.push(format!(
            "digital {}-bit{}{}{}",
            d.digital_bits,
            if d.wav { " wav" } else { "" },
            if d.flac { " flac" } else { "" },
            if d.mp3 { " mp3" } else { "" }
        ));
    }
    if d.cd {
        formats.push("cd".into());
    }
    if d.vinyl {
        formats.push(format!("vinyl {}-inch {} rpm", d.vinyl_size, d.vinyl_rpm));
    }
    if d.tape {
        formats.push(format!("tape {}", d.tape_kind));
    }
    if d.aac {
        formats.push("aac".into());
    }
    if d.opus {
        formats.push("opus".into());
    }
    let mut album = vec![
        ("tracks", Value::Num(p.songs().len() as f64)),
        ("files", Value::Num(p.tracks.len() as f64)),
        (
            "seconds",
            n1(inp.lengths.iter().sum::<f64>() + p.tracks.iter().map(|t| t.gap).sum::<f64>()),
        ),
    ];
    if names {
        album.push(("title", s(&p.album.title)));
        album.push(("artist", s(&p.album.artist)));
        album.push(("genre", s(&p.album.genre)));
    }
    let checks: Vec<Value> = inp
        .checks
        .iter()
        .map(|c| s(&if names { c.clone() } else { scrub(c, p) }))
        .collect();
    let notes: Vec<Value> = p
        .notes
        .iter()
        .map(|nt| {
            let mut v = vec![(
                "text",
                s(&if names {
                    nt.text.clone()
                } else {
                    scrub(&nt.text, p)
                }),
            )];
            if nt.track > 0 {
                v.push(("track", Value::Num(nt.track as f64)));
            }
            if !nt.when().is_empty() {
                v.push(("at", s(&nt.when())));
            }
            if nt.done {
                v.push(("done", Value::Bool(true)));
            }
            o(v)
        })
        .collect();
    // The versions kept (the five-step flow): what each changed, so a
    // reply can name the version sent with the client package.
    let versions: Vec<Value> = p
        .versions
        .iter()
        .map(|v| {
            let mut w = vec![
                ("version", s(&v.label())),
                ("kept", s(&v.created)),
                (
                    "note",
                    s(&if names {
                        v.note.clone()
                    } else {
                        scrub(&v.note, p)
                    }),
                ),
            ];
            if let Some(l) = v.lufs {
                w.push(("album_lufs", n1(l as f64)));
            }
            o(w)
        })
        .collect();
    let doc = o(vec![
        ("schema_version", Value::Num(niruai::SCHEMA_VERSION as f64)),
        ("app", s("NIRUMASTERLAB")),
        ("album", o(album)),
        (
            "row_columns",
            Value::Arr(
                ["at_s", "level_db"]
                    .iter()
                    .map(|x| s(x))
                    .chain(BANDS.iter().map(|b| s(&format!("{}_db", b.0))))
                    .collect(),
            ),
        ),
        ("tracks", Value::Arr(tracks)),
        (
            "master",
            o(vec![
                ("style", s(&p.style)),
                ("preset", s(&p.preset)),
                ("macros", Value::Obj(macros)),
            ]),
        ),
        (
            "deliverables",
            Value::Arr(formats.iter().map(|f| s(f)).collect()),
        ),
        ("checks", Value::Arr(checks)),
        ("notes", Value::Arr(notes)),
        ("versions", Value::Arr(versions)),
    ]);
    let text = doc.to_json();
    let bytes = text.len();
    let measured = inp
        .mixes
        .iter()
        .chain(&inp.masters)
        .filter(|x| x.is_some())
        .count();
    let summary = format!(
        "{:.1} KB: {} tracks, times, {}, {} checks, {}, no audio",
        bytes as f64 / 1024.0,
        p.tracks.len(),
        if measured > 0 {
            "loudness and tonal balance over time"
        } else {
            "not measured yet"
        },
        inp.checks.len(),
        if names { "names" } else { "no names" },
    );
    Outgoing {
        text,
        bytes,
        summary,
    }
}

/// The checks in words for a request: "CD: CHECK: ... (what to do)",
/// or "Digital: OK".
pub fn check_lines(st: &[crate::readiness::Status]) -> Vec<String> {
    let mut out = Vec::new();
    for x in st {
        let word = match x.level {
            crate::checks::Level::Fail => "FIX",
            crate::checks::Level::Warn => "CHECK",
            crate::checks::Level::Info => "NOTE",
            crate::checks::Level::Pass => "OK",
        };
        if x.issues.is_empty() {
            out.push(format!("{}: {word}", x.kind.name()));
        }
        for i in &x.issues {
            out.push(format!(
                "{}: {word}: {}{}",
                x.kind.name(),
                i.text,
                if i.hint.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", i.hint)
                }
            ));
        }
    }
    out
}

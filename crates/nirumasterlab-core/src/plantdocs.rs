//! Documents for the pressing plant, made from the disc layout as written
//! to the DDP and the project's metadata:
//!
//! * the **PQ sheet**: every track and index with its absolute start
//!   (MM:SS:FF, 75 frames a second), the track length and pregap, ISRC,
//!   pre-emphasis and copy flags, the CD-Text title and performer, the
//!   UPC/EAN, the lead-out and running time, and the DDP checksum;
//! * the **ISRC list**: track, ISRC, title, artist, duration (also as CSV);
//! * the **label copy**: the release (title, artist, label, catalogue
//!   number, release date, UPC/EAN, the (C) and (P) lines, publisher) and
//!   per track the title, artist, duration, composer, lyricist, publisher,
//!   ISWC, ISRC and the explicit flag.
//!
//! Each comes as plain text (UTF-8), a self-contained HTML page in the
//! style of the reports, and a PDF (see [`crate::pdf`]: WinAnsi text, so
//! the sound recording sign ℗ prints as "(P)" there). The CSV is UTF-8 with
//! a byte order mark and CRLF line ends (RFC 4180 quoting), which is what
//! spreadsheet programs on every system open with the right letters.
//!
//! The disc positions are sectors of the image from 0, as in [`crate::cd`]:
//! track 1 index 0 at 00:00:00 and index 1 at 00:02:00 or later, so the
//! times are the absolute times a CD player and the plant's PQ editor show.
//! Track `i` of the disc goes with track `i` of the project.

use crate::cd::{self, Disc, SAMPLES_PER_SECTOR};
use crate::pdf::{Align, Column, Font, Layout};
use crate::project::{Project, Track};
use std::path::{Path, PathBuf};

/// What the documents need beyond the disc and the project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlantExtra {
    /// The DDP image's checksum (the MD5 of IMAGE.DAT, or what the plant
    /// asks for), printed on the PQ sheet; empty: left out.
    pub ddp_md5: String,
    /// The date the documents are made ("2026-12-01"); empty: left out.
    pub created: String,
    /// Who mastered it ("Studio, Engineer"); empty: left out.
    pub mastered_by: String,
    /// Free notes for the plant, printed at the end of the PQ sheet.
    pub notes: Vec<String>,
}

/// The file names [`write_plant_docs`] writes, in order.
pub const FILES: [&str; 10] = [
    "PQ-Sheet.txt",
    "PQ-Sheet.html",
    "PQ-Sheet.pdf",
    "ISRC-List.txt",
    "ISRC-List.csv",
    "ISRC-List.html",
    "ISRC-List.pdf",
    "Label-Copy.txt",
    "Label-Copy.html",
    "Label-Copy.pdf",
];

// ------------------------------------------------------------------ model

/// One row of the PQ list: a track's index.
#[derive(Clone, Debug, PartialEq)]
struct PqRow {
    track: usize,
    index: usize,
    start: u32,
    /// On index 1 rows: the track length (index 1 to the next track's
    /// index 0 or the lead-out) and the pregap.
    length: Option<u32>,
    pregap: Option<u32>,
    isrc: String,
    flags: String,
    title: String,
    performer: String,
}

/// "SE-XYZ-26-00001" for a 12 character ISRC (anything else unchanged).
pub fn format_isrc(isrc: &str) -> String {
    if isrc.len() == 12 && isrc.is_ascii() {
        format!(
            "{}-{}-{}-{}",
            &isrc[0..2],
            &isrc[2..5],
            &isrc[5..7],
            &isrc[7..12]
        )
    } else {
        isrc.to_string()
    }
}

/// "3:07" for a length in sectors (seconds rounded down, as players show).
pub fn duration(sectors: u32) -> String {
    let s = sectors / cd::SECTORS_PER_SECOND;
    format!("{}:{:02}", s / 60, s % 60)
}

fn meta(p: &Project, i: usize) -> Option<&Track> {
    p.tracks.get(i)
}

fn track_title(disc: &Disc, p: &Project, i: usize) -> String {
    if let Some(t) = meta(p, i) {
        let n = t.name();
        if !n.trim().is_empty() {
            return n;
        }
    }
    let t = &disc.tracks[i].title;
    if t.is_empty() {
        format!("Track {}", i + 1)
    } else {
        t.clone()
    }
}

fn track_artist(disc: &Disc, p: &Project, i: usize) -> String {
    if let Some(t) = meta(p, i) {
        if !t.artist.is_empty() {
            return t.artist.clone();
        }
    }
    if !disc.tracks[i].performer.is_empty() {
        return disc.tracks[i].performer.clone();
    }
    if !p.album.artist.is_empty() {
        p.album.artist.clone()
    } else {
        disc.performer.clone()
    }
}

fn track_isrc(disc: &Disc, p: &Project, i: usize) -> String {
    let d = &disc.tracks[i].isrc;
    if !d.is_empty() {
        return d.clone();
    }
    meta(p, i)
        .map(|t| cd::normalize_isrc(&t.isrc))
        .unwrap_or_default()
}

fn pq_rows(disc: &Disc) -> Vec<PqRow> {
    let mut rows = Vec::new();
    for (i, t) in disc.tracks.iter().enumerate() {
        let n = i + 1;
        let mut flags = Vec::new();
        if t.pre_emphasis {
            flags.push("PRE");
        }
        if t.copy_permitted {
            flags.push("DCP");
        }
        let base = PqRow {
            track: n,
            index: 0,
            start: t.pregap_start,
            length: None,
            pregap: None,
            isrc: String::new(),
            flags: String::new(),
            title: String::new(),
            performer: String::new(),
        };
        if t.pregap_start < t.start {
            rows.push(base.clone());
        }
        rows.push(PqRow {
            index: 1,
            start: t.start,
            length: Some(cd::track_length_sectors(disc, i)),
            pregap: Some(t.start - t.pregap_start.min(t.start)),
            isrc: format_isrc(&t.isrc),
            flags: flags.join(" "),
            title: t.title.clone(),
            performer: t.performer.clone(),
            ..base.clone()
        });
        for (k, &x) in t.indexes.iter().enumerate() {
            rows.push(PqRow {
                index: k + 2,
                start: x,
                ..base.clone()
            });
        }
    }
    rows
}

fn album_title(disc: &Disc, p: &Project) -> String {
    if !p.album.title.is_empty() {
        p.album.title.clone()
    } else {
        disc.title.clone()
    }
}

fn album_artist(disc: &Disc, p: &Project) -> String {
    if !p.album.artist.is_empty() {
        p.album.artist.clone()
    } else {
        disc.performer.clone()
    }
}

fn upc(disc: &Disc, p: &Project) -> String {
    if !disc.upc_ean.is_empty() {
        disc.upc_ean.clone()
    } else {
        cd::normalize_upc(&p.album.upc)
    }
}

/// "© 2026 Label" from a copyright line that may already carry the sign.
fn c_line(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        return String::new();
    }
    let rest = t
        .strip_prefix('\u{a9}')
        .or_else(|| t.strip_prefix("(C)"))
        .or_else(|| t.strip_prefix("(c)"))
        .unwrap_or(t)
        .trim_start();
    format!("\u{a9} {rest}")
}

/// "℗ 2026 Label" (the PDF prints "(P) 2026 Label").
fn p_line(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        return String::new();
    }
    let rest = t
        .strip_prefix('\u{2117}')
        .or_else(|| t.strip_prefix("(P)"))
        .or_else(|| t.strip_prefix("(p)"))
        .unwrap_or(t)
        .trim_start();
    format!("\u{2117} {rest}")
}

/// The header fields every document shows: (name, value), empty values left out.
fn release_fields(disc: &Disc, p: &Project, extra: &PlantExtra) -> Vec<(String, String)> {
    let a = &p.album;
    let rows = [
        ("Album", album_title(disc, p)),
        ("Artist", album_artist(disc, p)),
        ("Label", a.label.clone()),
        ("Catalogue no.", a.catalog.clone()),
        ("UPC/EAN", upc(disc, p)),
        ("Release date", a.release_date.clone()),
        ("Mastered by", extra.mastered_by.clone()),
        ("Date", extra.created.clone()),
    ];
    rows.into_iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| (k.to_string(), v))
        .collect()
}

fn pq_fields(disc: &Disc, p: &Project, extra: &PlantExtra) -> Vec<(String, String)> {
    let mut f = release_fields(disc, p, extra);
    f.push(("Tracks".into(), disc.tracks.len().to_string()));
    f.push((
        "Lead-out".into(),
        format!(
            "{} ({} sectors)",
            cd::format_msf(disc.total_sectors),
            disc.total_sectors
        ),
    ));
    f.push((
        "Running time".into(),
        format!(
            "{} (with the 2 s pregap of track 1)",
            cd::format_msf(disc.total_sectors)
        ),
    ));
    if !disc.title.is_empty() || !disc.performer.is_empty() {
        f.push((
            "CD-Text".into(),
            format!("{} / {}", disc.title, disc.performer),
        ));
    } else {
        f.push(("CD-Text".into(), "none".into()));
    }
    if !extra.ddp_md5.is_empty() {
        f.push(("DDP MD5".into(), extra.ddp_md5.clone()));
    }
    f
}

const PQ_NOTE: &str = "Times are absolute disc time MM:SS:FF (75 frames per second). \
Track 1 index 0 is at 00:00:00 and its index 1 at 00:02:00 or later; a pregap is \
the time from a track's index 0 to its index 1. Flags: PRE pre-emphasis, DCP digital \
copy permitted.";

fn pq_table(disc: &Disc) -> (Vec<&'static str>, Vec<Vec<String>>) {
    let head = vec![
        "Trk",
        "Idx",
        "Start",
        "Length",
        "Pregap",
        "ISRC",
        "Flags",
        "Title",
        "Performer",
    ];
    let mut rows: Vec<Vec<String>> = pq_rows(disc)
        .into_iter()
        .map(|r| {
            vec![
                format!("{:02}", r.track),
                format!("{:02}", r.index),
                cd::format_msf(r.start),
                r.length.map(cd::format_msf).unwrap_or_default(),
                r.pregap.map(cd::format_msf).unwrap_or_default(),
                r.isrc,
                r.flags,
                r.title,
                r.performer,
            ]
        })
        .collect();
    rows.push(vec![
        "AA".into(),
        String::new(),
        cd::format_msf(disc.total_sectors),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        "Lead-out".into(),
        String::new(),
    ]);
    (head, rows)
}

fn isrc_table(disc: &Disc, p: &Project) -> (Vec<&'static str>, Vec<Vec<String>>) {
    let head = vec!["Track", "ISRC", "Title", "Artist", "Duration", "Start"];
    let rows = (0..disc.tracks.len())
        .map(|i| {
            vec![
                format!("{:02}", i + 1),
                format_isrc(&track_isrc(disc, p, i)),
                track_title(disc, p, i),
                track_artist(disc, p, i),
                duration(cd::track_length_sectors(disc, i)),
                cd::format_msf(disc.tracks[i].start),
            ]
        })
        .collect();
    (head, rows)
}

fn label_fields(disc: &Disc, p: &Project, extra: &PlantExtra) -> Vec<(String, String)> {
    let mut f = release_fields(disc, p, extra);
    let a = &p.album;
    let more = [
        ("Genre", a.genre.clone()),
        ("Year", a.year.clone()),
        ("Publisher", a.publisher.clone()),
        ("Copyright", c_line(&a.copyright)),
        ("Phonographic", p_line(&a.p_line)),
        (
            "Running time",
            duration(disc.total_sectors.saturating_sub(cd::FIRST_PREGAP)),
        ),
    ];
    f.extend(
        more.into_iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| (k.to_string(), v)),
    );
    f
}

fn label_tracks(disc: &Disc, p: &Project) -> (Vec<&'static str>, Vec<Vec<String>>) {
    let head = vec!["No", "Title", "Artist", "Time", "ISRC", "Explicit"];
    let rows = (0..disc.tracks.len())
        .map(|i| {
            let explicit = meta(p, i).map(|t| t.explicit).unwrap_or(false);
            vec![
                (i + 1).to_string(),
                track_title(disc, p, i),
                track_artist(disc, p, i),
                duration(cd::track_length_sectors(disc, i)),
                format_isrc(&track_isrc(disc, p, i)),
                if explicit { "Yes" } else { "No" }.to_string(),
            ]
        })
        .collect();
    (head, rows)
}

fn label_credits(disc: &Disc, p: &Project) -> (Vec<&'static str>, Vec<Vec<String>>) {
    let head = vec!["No", "Composer", "Lyricist", "Publisher", "ISWC"];
    let rows = (0..disc.tracks.len())
        .map(|i| {
            let t = meta(p, i);
            let get = |f: fn(&Track) -> &str| t.map(|t| f(t).to_string()).unwrap_or_default();
            let mut composer = get(|t| &t.composer);
            if composer.is_empty() {
                composer = disc.tracks[i].composer.clone();
            }
            let mut publisher = get(|t| &t.publisher);
            if publisher.is_empty() {
                publisher = p.album.publisher.clone();
            }
            vec![
                (i + 1).to_string(),
                composer,
                get(|t| &t.lyricist),
                publisher,
                get(|t| &t.iswc),
            ]
        })
        .collect();
    (head, rows)
}

// ------------------------------------------------------------------ text

fn text_fields(o: &mut String, fields: &[(String, String)]) {
    let w = fields
        .iter()
        .map(|(k, _)| k.chars().count())
        .max()
        .unwrap_or(0)
        + 2;
    for (k, v) in fields {
        let key = format!("{k}:");
        o.push_str(&format!("{key:<w$}{v}\n"));
    }
}

/// A fixed-width table; the last column is not padded.
fn text_table(o: &mut String, head: &[&str], rows: &[Vec<String>]) {
    let n = head.len();
    let mut w: Vec<usize> = head.iter().map(|h| h.chars().count()).collect();
    for r in rows {
        for (i, c) in r.iter().enumerate().take(n) {
            w[i] = w[i].max(c.chars().count());
        }
    }
    let line = |cells: Vec<&str>| -> String {
        let mut s = String::new();
        for (i, c) in cells.iter().enumerate() {
            if i + 1 == n {
                s.push_str(c);
            } else {
                s.push_str(c);
                let pad = w[i] - c.chars().count() + 2;
                s.push_str(&" ".repeat(pad));
            }
        }
        s.trim_end().to_string() + "\n"
    };
    o.push_str(&line(head.to_vec()));
    let total: usize = w.iter().sum::<usize>() + 2 * (n - 1);
    o.push_str(&"-".repeat(total.min(120)));
    o.push('\n');
    for r in rows {
        o.push_str(&line(r.iter().map(String::as_str).collect()));
    }
}

fn heading(o: &mut String, s: &str) {
    o.push_str(s);
    o.push('\n');
    o.push_str(&"=".repeat(s.chars().count()));
    o.push_str("\n\n");
}

/// The PQ sheet as plain text.
pub fn pq_sheet_text(disc: &Disc, p: &Project, extra: &PlantExtra) -> String {
    let mut o = String::new();
    heading(&mut o, "PQ SHEET");
    text_fields(&mut o, &pq_fields(disc, p, extra));
    o.push('\n');
    let (head, rows) = pq_table(disc);
    text_table(&mut o, &head, &rows);
    o.push('\n');
    o.push_str(PQ_NOTE);
    o.push('\n');
    for n in &extra.notes {
        o.push_str(&format!("\nNote: {n}\n"));
    }
    o
}

/// The ISRC list as plain text.
pub fn isrc_list_text(disc: &Disc, p: &Project, extra: &PlantExtra) -> String {
    let mut o = String::new();
    heading(&mut o, "ISRC LIST");
    text_fields(&mut o, &release_fields(disc, p, extra));
    o.push('\n');
    let (head, rows) = isrc_table(disc, p);
    text_table(&mut o, &head, &rows);
    o
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// The ISRC list as CSV (UTF-8 with a byte order mark, CRLF).
pub fn isrc_list_csv(disc: &Disc, p: &Project) -> String {
    let (head, rows) = isrc_table(disc, p);
    let mut o = String::from("\u{feff}");
    o.push_str(&head.join(","));
    o.push_str(",UPC/EAN\r\n");
    let code = upc(disc, p);
    for r in rows {
        let mut cells: Vec<String> = r.iter().map(|c| csv_field(c)).collect();
        cells.push(csv_field(&code));
        o.push_str(&cells.join(","));
        o.push_str("\r\n");
    }
    o
}

/// The label copy as plain text.
pub fn label_copy_text(disc: &Disc, p: &Project, extra: &PlantExtra) -> String {
    let mut o = String::new();
    heading(&mut o, "LABEL COPY");
    text_fields(&mut o, &label_fields(disc, p, extra));
    o.push_str("\nTracks\n\n");
    let (head, rows) = label_tracks(disc, p);
    text_table(&mut o, &head, &rows);
    o.push_str("\nCredits\n\n");
    let (head, rows) = label_credits(disc, p);
    text_table(&mut o, &head, &rows);
    o
}

// ------------------------------------------------------------------ HTML

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const STYLE: &str = "<style>
:root{--bg:#f6f4ef;--fg:#1d1b18;--mute:#6b665c;--line:#d8d2c4}
@media (prefers-color-scheme:dark){:root{--bg:#141311;--fg:#ebe6db;--mute:#9b948a;--line:#34312b}}
body{background:var(--bg);color:var(--fg);font:15px/1.45 system-ui,sans-serif;max-width:1100px;margin:24px auto;padding:0 16px}
h1{font-size:22px;margin:0 0 4px}h2{font-size:16px;margin:28px 0 8px;letter-spacing:.06em;text-transform:uppercase;color:var(--mute)}
.meta{color:var(--mute)}table{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums}
th,td{padding:5px 8px;border-bottom:1px solid var(--line);text-align:left}
td.mono{font-family:ui-monospace,monospace;font-size:13px}
.wrap{overflow-x:auto}.kv td:first-child{color:var(--mute);width:12em}
@media print{body{margin:0;background:#fff;color:#000}}
</style>";

fn html_page(title: &str, album: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{t}: {a}</title>{STYLE}</head><body><h1>{t}: {a}</h1>\
<div class=\"meta\">NIRUMASTERLAB {v}</div>{body}</body></html>\n",
        t = esc(title),
        a = esc(if album.is_empty() { "Untitled" } else { album }),
        v = env!("CARGO_PKG_VERSION"),
    )
}

fn html_fields(fields: &[(String, String)]) -> String {
    let mut o = String::from("<div class=\"wrap\"><table class=\"kv\">");
    for (k, v) in fields {
        o.push_str(&format!("<tr><td>{}</td><td>{}</td></tr>", esc(k), esc(v)));
    }
    o.push_str("</table></div>");
    o
}

fn html_table(head: &[&str], rows: &[Vec<String>], mono: &[usize]) -> String {
    let mut o = String::from("<div class=\"wrap\"><table><tr>");
    for h in head {
        o.push_str(&format!("<th>{}</th>", esc(h)));
    }
    o.push_str("</tr>");
    for r in rows {
        o.push_str("<tr>");
        for (i, c) in r.iter().enumerate() {
            if mono.contains(&i) {
                o.push_str(&format!("<td class=\"mono\">{}</td>", esc(c)));
            } else {
                o.push_str(&format!("<td>{}</td>", esc(c)));
            }
        }
        o.push_str("</tr>");
    }
    o.push_str("</table></div>");
    o
}

/// The PQ sheet as an HTML page.
pub fn pq_sheet_html(disc: &Disc, p: &Project, extra: &PlantExtra) -> String {
    let (head, rows) = pq_table(disc);
    let mut body = html_fields(&pq_fields(disc, p, extra));
    body.push_str("<h2>PQ list</h2>");
    body.push_str(&html_table(&head, &rows, &[2, 3, 4, 5]));
    body.push_str(&format!("<p class=\"meta\">{}</p>", esc(PQ_NOTE)));
    if !extra.notes.is_empty() {
        body.push_str("<h2>Notes</h2><ul>");
        for n in &extra.notes {
            body.push_str(&format!("<li>{}</li>", esc(n)));
        }
        body.push_str("</ul>");
    }
    html_page("PQ sheet", &album_title(disc, p), &body)
}

/// The ISRC list as an HTML page.
pub fn isrc_list_html(disc: &Disc, p: &Project, extra: &PlantExtra) -> String {
    let (head, rows) = isrc_table(disc, p);
    let mut body = html_fields(&release_fields(disc, p, extra));
    body.push_str("<h2>ISRC</h2>");
    body.push_str(&html_table(&head, &rows, &[1, 5]));
    html_page("ISRC list", &album_title(disc, p), &body)
}

/// The label copy as an HTML page.
pub fn label_copy_html(disc: &Disc, p: &Project, extra: &PlantExtra) -> String {
    let mut body = html_fields(&label_fields(disc, p, extra));
    let (head, rows) = label_tracks(disc, p);
    body.push_str("<h2>Tracks</h2>");
    body.push_str(&html_table(&head, &rows, &[4]));
    let (head, rows) = label_credits(disc, p);
    body.push_str("<h2>Credits</h2>");
    body.push_str(&html_table(&head, &rows, &[4]));
    html_page("Label copy", &album_title(disc, p), &body)
}

// ------------------------------------------------------------------ PDF

fn pdf_doc(kind: &str, disc: &Disc, p: &Project, extra: &PlantExtra) -> Layout {
    let album = album_title(disc, p);
    let artist = album_artist(disc, p);
    let footer = if artist.is_empty() {
        format!("{kind}: {album}")
    } else {
        format!("{kind}: {artist}, {album}")
    };
    let mut l = Layout::new(&footer);
    l.pdf
        .set_info(&format!("{kind}: {album}"), &artist, kind, &extra.created);
    l.title(&format!("{kind}: {album}"));
    l
}

fn cols(spec: &[(&str, f32, Align, bool)]) -> Vec<Column> {
    spec.iter()
        .map(|&(t, w, a, mono)| {
            let c = Column::new(t, w, a);
            if mono {
                c.mono()
            } else {
                c
            }
        })
        .collect()
}

/// The PQ sheet as a PDF.
pub fn pq_sheet_pdf(disc: &Disc, p: &Project, extra: &PlantExtra) -> Vec<u8> {
    let mut l = pdf_doc("PQ sheet", disc, p, extra);
    l.key_values(&pq_fields(disc, p, extra), 95.0);
    l.heading("PQ list");
    let (_, rows) = pq_table(disc);
    let c = cols(&[
        ("Trk", 26.0, Align::Left, false),
        ("Idx", 24.0, Align::Left, false),
        ("Start", 52.0, Align::Left, true),
        ("Length", 52.0, Align::Left, true),
        ("Pregap", 52.0, Align::Left, true),
        ("ISRC", 86.0, Align::Left, true),
        ("Flags", 34.0, Align::Left, false),
        ("Title", 91.0, Align::Left, false),
        ("Performer", 78.0, Align::Left, false),
    ]);
    l.table(&c, &rows);
    l.space(6.0);
    l.paragraph(PQ_NOTE, Font::Helvetica, 8.0);
    if !extra.notes.is_empty() {
        l.heading("Notes");
        for n in &extra.notes {
            l.paragraph(n, Font::Helvetica, 9.5);
        }
    }
    l.finish()
}

/// The ISRC list as a PDF.
pub fn isrc_list_pdf(disc: &Disc, p: &Project, extra: &PlantExtra) -> Vec<u8> {
    let mut l = pdf_doc("ISRC list", disc, p, extra);
    l.key_values(&release_fields(disc, p, extra), 95.0);
    l.heading("ISRC");
    let (_, rows) = isrc_table(disc, p);
    let c = cols(&[
        ("Track", 34.0, Align::Left, false),
        ("ISRC", 98.0, Align::Left, true),
        ("Title", 140.0, Align::Left, false),
        ("Artist", 110.0, Align::Left, false),
        ("Duration", 48.0, Align::Right, false),
        ("Start", 60.0, Align::Left, true),
    ]);
    l.table(&c, &rows);
    l.finish()
}

/// The label copy as a PDF.
pub fn label_copy_pdf(disc: &Disc, p: &Project, extra: &PlantExtra) -> Vec<u8> {
    let mut l = pdf_doc("Label copy", disc, p, extra);
    l.key_values(&label_fields(disc, p, extra), 95.0);
    l.heading("Tracks");
    let (_, rows) = label_tracks(disc, p);
    let c = cols(&[
        ("No", 24.0, Align::Right, false),
        ("Title", 160.0, Align::Left, false),
        ("Artist", 110.0, Align::Left, false),
        ("Time", 38.0, Align::Right, false),
        ("ISRC", 98.0, Align::Left, true),
        ("Explicit", 44.0, Align::Left, false),
    ]);
    l.table(&c, &rows);
    l.heading("Credits");
    let (_, rows) = label_credits(disc, p);
    let c = cols(&[
        ("No", 24.0, Align::Right, false),
        ("Composer", 125.0, Align::Left, false),
        ("Lyricist", 115.0, Align::Left, false),
        ("Publisher", 125.0, Align::Left, false),
        ("ISWC", 85.0, Align::Left, true),
    ]);
    l.table(&c, &rows);
    l.finish()
}

// ------------------------------------------------------------------ files

/// Write every plant document into `dir` (created if needed): the names in
/// [`FILES`]. Returns the paths written.
pub fn write_plant_docs(
    dir: &Path,
    disc: &Disc,
    project: &Project,
    extra: &PlantExtra,
) -> Result<Vec<PathBuf>, String> {
    if disc.tracks.is_empty() {
        return Err("the disc has no tracks".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    let p = project;
    let docs: [(&str, Vec<u8>); 10] = [
        (FILES[0], pq_sheet_text(disc, p, extra).into_bytes()),
        (FILES[1], pq_sheet_html(disc, p, extra).into_bytes()),
        (FILES[2], pq_sheet_pdf(disc, p, extra)),
        (FILES[3], isrc_list_text(disc, p, extra).into_bytes()),
        (FILES[4], isrc_list_csv(disc, p).into_bytes()),
        (FILES[5], isrc_list_html(disc, p, extra).into_bytes()),
        (FILES[6], isrc_list_pdf(disc, p, extra)),
        (FILES[7], label_copy_text(disc, p, extra).into_bytes()),
        (FILES[8], label_copy_html(disc, p, extra).into_bytes()),
        (FILES[9], label_copy_pdf(disc, p, extra)),
    ];
    let mut out = Vec::new();
    for (name, data) in docs {
        let path = dir.join(name);
        std::fs::write(&path, data).map_err(|e| format!("cannot write {name}: {e}"))?;
        out.push(path);
    }
    Ok(out)
}

const _: () = assert!(SAMPLES_PER_SECTOR == 588);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cd::CdTrack;
    use crate::pdf::tests::{check_structure, pdftotext, shown_text};

    /// A Swedish album: 4 tracks, a 3 s pregap before track 3, an index 2
    /// in track 4, UPC, ISRCs, full metadata on the project.
    fn album() -> (Disc, Project) {
        let titles = [
            "\u{d6}dets V\u{e4}g",
            "\u{c5}skans Tempel",
            "M\u{f6}rker \u{f6}ver \u{c4}lven",
            "Sist, \"slut\"",
        ];
        let lens = [200u32, 245, 187, 431]; // seconds from index 1
        let mut d = Disc {
            upc_ean: "0036000291452".into(),
            title: "M\u{f6}rkrets Tid".into(),
            performer: "Svart\u{e5}".into(),
            ..Default::default()
        };
        let mut pos = 0;
        for (i, &l) in lens.iter().enumerate() {
            let pregap = match i {
                0 => 150,
                2 => 225,
                _ => 0,
            };
            let mut t = CdTrack {
                title: titles[i].into(),
                performer: "Svart\u{e5}".into(),
                isrc: format!("SEXYZ26{:05}", i + 1),
                pregap_start: pos,
                start: pos + pregap,
                ..Default::default()
            };
            if i == 3 {
                t.indexes = vec![t.start + 120 * 75];
            }
            pos += pregap + l * 75;
            d.tracks.push(t);
        }
        d.total_sectors = pos;
        let mut p = Project::default();
        p.album.title = "M\u{f6}rkrets Tid".into();
        p.album.artist = "Svart\u{e5}".into();
        p.album.label = "Nattsk\u{e4}rm Records".into();
        p.album.catalog = "NSR-013".into();
        p.album.release_date = "2027-03-13".into();
        p.album.upc = "036000291452".into();
        p.album.copyright = "2027 Nattsk\u{e4}rm Records".into();
        p.album.p_line = "\u{2117} 2027 Svart\u{e5}".into();
        p.album.publisher = "Dimma F\u{f6}rlag".into();
        p.album.genre = "Doom".into();
        for (i, t) in titles.iter().enumerate() {
            let mut tr = Track {
                title: t.to_string(),
                composer: "Anna \u{d6}st".into(),
                lyricist: if i == 1 {
                    "Bj\u{f6}rn \u{c5}s".into()
                } else {
                    String::new()
                },
                iswc: format!("T-123.456.78{i}-{}", i + 1),
                isrc: format!("SE-XYZ-26-{:05}", i + 1),
                explicit: i == 3,
                ..Default::default()
            };
            if i == 2 {
                tr.artist = "Svart\u{e5} & K\u{f6}ren".into();
                tr.publisher = "Egen Utg\u{e5}va".into();
            }
            p.tracks.push(tr);
        }
        (d, p)
    }

    fn extra() -> PlantExtra {
        PlantExtra {
            ddp_md5: "0123456789abcdef0123456789abcdef".into(),
            created: "2026-12-01".into(),
            mastered_by: "NIRU Studio, Niru".into(),
            notes: vec!["Glass master at 1x, please.".into()],
        }
    }

    #[test]
    fn pq_rows_and_times() {
        let (d, _) = album();
        let r = pq_rows(&d);
        let ids: Vec<(usize, usize, String)> = r
            .iter()
            .map(|r| (r.track, r.index, cd::format_msf(r.start)))
            .collect();
        assert_eq!(
            ids,
            vec![
                (1, 0, "00:00:00".into()),
                (1, 1, "00:02:00".into()),
                (2, 1, "03:22:00".into()),
                (3, 0, "07:27:00".into()),
                (3, 1, "07:30:00".into()),
                (4, 1, "10:37:00".into()),
                (4, 2, "12:37:00".into()),
            ]
        );
        assert_eq!(r[1].length, Some(200 * 75));
        assert_eq!(r[1].pregap, Some(150));
        assert_eq!(r[4].pregap, Some(225));
        assert_eq!(r[1].isrc, "SE-XYZ-26-00001");
    }

    #[test]
    fn pq_sheet_text_content() {
        let (d, p) = album();
        let t = pq_sheet_text(&d, &p, &extra());
        assert!(t.starts_with("PQ SHEET\n========\n\n"));
        assert!(t.contains("Album:         M\u{f6}rkrets Tid\n"), "{t}");
        assert!(t.contains("UPC/EAN:       0036000291452\n"));
        assert!(
            t.contains("Lead-out:      17:48:00 (80100 sectors)\n"),
            "{t}"
        );
        assert!(t.contains("DDP MD5:       0123456789abcdef0123456789abcdef\n"));
        assert!(t.contains(
            "01   01   00:02:00  03:20:00  00:02:00  SE-XYZ-26-00001         \u{d6}dets V\u{e4}g"
        ), "{t}");
        assert!(t.contains("03   00   07:27:00\n"));
        assert!(t.contains("04   02   12:37:00\n"));
        assert!(
            t.contains(
                "AA        17:48:00                                              Lead-out\n"
            ),
            "{t}"
        );
        assert!(t.contains("Note: Glass master at 1x, please."));
    }

    #[test]
    fn isrc_list_text_and_csv() {
        let (d, p) = album();
        let t = isrc_list_text(&d, &p, &extra());
        assert!(t.contains("03     SE-XYZ-26-00003  M\u{f6}rker \u{f6}ver \u{c4}lven  Svart\u{e5} & K\u{f6}ren  3:07      07:30:00"), "{t}");
        let c = isrc_list_csv(&d, &p);
        assert!(c.starts_with("\u{feff}Track,ISRC,Title,Artist,Duration,Start,UPC/EAN\r\n"));
        assert!(c.contains("\r\n04,SE-XYZ-26-00004,\"Sist, \"\"slut\"\"\",Svart\u{e5},7:11,10:37:00,0036000291452\r\n"), "{c}");
        assert_eq!(c.matches("\r\n").count(), 5);
    }

    #[test]
    fn label_copy_content() {
        let (d, p) = album();
        let t = label_copy_text(&d, &p, &extra());
        assert!(t.contains("Label:         Nattsk\u{e4}rm Records\n"), "{t}");
        assert!(t.contains("Catalogue no.: NSR-013\n"));
        assert!(t.contains("Release date:  2027-03-13\n"));
        assert!(t.contains("Copyright:     \u{a9} 2027 Nattsk\u{e4}rm Records\n"));
        assert!(t.contains("Phonographic:  \u{2117} 2027 Svart\u{e5}\n"));
        assert!(t.contains("Running time:  17:46\n"));
        assert!(
            t.contains(
                "4   Sist, \"slut\"       Svart\u{e5}          7:11  SE-XYZ-26-00004  Yes\n"
            ),
            "{t}"
        );
        assert!(
            t.contains(
                "2   Anna \u{d6}st  Bj\u{f6}rn \u{c5}s  Dimma F\u{f6}rlag  T-123.456.781-2\n"
            ),
            "{t}"
        );
        assert!(
            t.contains("3   Anna \u{d6}st            Egen Utg\u{e5}va   T-123.456.782-3\n"),
            "{t}"
        );
        let h = label_copy_html(&d, &p, &extra());
        assert!(h.contains("<td>Sist, &quot;slut&quot;</td>"));
        assert!(h.contains("<title>Label copy: M\u{f6}rkrets Tid</title>"));
    }

    #[test]
    fn pdfs_are_valid_and_show_the_text() {
        let (d, p) = album();
        let e = extra();
        for (pdf, must) in [
            (
                pq_sheet_pdf(&d, &p, &e),
                vec![
                    "PQ sheet: M\u{f6}rkrets Tid",
                    "SE-XYZ-26-00003",
                    "17:48:00",
                    "\u{d6}dets V\u{e4}g",
                    "0123456789abcdef0123456789abcdef",
                ],
            ),
            (
                isrc_list_pdf(&d, &p, &e),
                vec![
                    "ISRC list: M\u{f6}rkrets Tid",
                    "SE-XYZ-26-00004",
                    "M\u{f6}rker \u{f6}ver \u{c4}lven",
                ],
            ),
            (
                label_copy_pdf(&d, &p, &e),
                vec![
                    "(P) 2027 Svart\u{e5}",
                    "\u{a9} 2027 Nattsk\u{e4}rm Records",
                    "Bj\u{f6}rn \u{c5}s",
                    "Yes",
                    "T-123.456.783-4",
                ],
            ),
        ] {
            let streams = check_structure(&pdf);
            let shown: Vec<String> = streams.iter().flat_map(|s| shown_text(s)).collect();
            for m in must {
                assert!(shown.iter().any(|s| s.contains(m)), "{m} not in {shown:?}");
            }
            if let Some(t) = pdftotext(&pdf) {
                assert!(t.contains("M\u{f6}rkrets Tid"), "{t}");
            }
        }
    }

    #[test]
    fn long_album_pages() {
        // 99 tracks with an index each: the PQ list spans pages.
        let (mut d, p) = album();
        let mut pos = d.total_sectors;
        while d.tracks.len() < 99 {
            d.tracks.push(CdTrack {
                title: format!("Sp\u{e5}r {}", d.tracks.len() + 1),
                pregap_start: pos,
                start: pos,
                indexes: vec![pos + 75],
                ..Default::default()
            });
            pos += 300;
        }
        d.total_sectors = pos;
        let pdf = pq_sheet_pdf(&d, &p, &extra());
        let streams = check_structure(&pdf);
        assert!(streams.len() >= 3);
        let shown: Vec<String> = streams.iter().flat_map(|s| shown_text(s)).collect();
        assert!(shown.iter().any(|s| s == "Sp\u{e5}r 99"));
        assert!(shown
            .iter()
            .any(|s| s == &format!("Page {0} of {0}", streams.len())));
    }

    #[test]
    fn writes_every_file() {
        let (d, p) = album();
        let dir = std::env::temp_dir().join(format!("nirumasterlab-plant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let files = write_plant_docs(&dir.join("Plant"), &d, &p, &extra()).unwrap();
        assert_eq!(files.len(), FILES.len());
        for (f, n) in files.iter().zip(FILES) {
            assert_eq!(f.file_name().unwrap().to_str().unwrap(), n);
            assert!(std::fs::metadata(f).unwrap().len() > 100);
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(write_plant_docs(&dir, &Disc::default(), &p, &extra()).is_err());
    }

    #[test]
    fn helpers() {
        assert_eq!(format_isrc("SEXYZ2600001"), "SE-XYZ-26-00001");
        assert_eq!(format_isrc(""), "");
        assert_eq!(duration(75 * 187 + 74), "3:07");
        assert_eq!(c_line("(C) 2027 X"), "\u{a9} 2027 X");
        assert_eq!(c_line("\u{a9}2027 X"), "\u{a9} 2027 X");
        assert_eq!(p_line("2027 X"), "\u{2117} 2027 X");
        assert_eq!(p_line(""), "");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
    }
}

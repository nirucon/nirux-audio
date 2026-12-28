//! The client package (0.60): one folder (and the same as a .zip) to send
//! to the band or the label. MP3 previews per track (320 kbit/s or V0,
//! made by the caller from the render's masters), `Summary.txt` and
//! `Summary.pdf` (the tracks, their times, the loudness and what each
//! platform does with it, what to listen for, the version notes) and
//! `Feedback.txt`, a sheet where the client writes comments with times.
//! Names are plain ASCII ("01_The_Hill_of_Cachtice.mp3") so they survive
//! any mail program, file system and zip tool.
//!
//! A filled-in sheet comes back as text: `parse_feedback` turns every
//! line with a time ("1:42 too loud", "0:24-0:31 bells too quiet") into a
//! note at that time in its song; the app shows the notes on the timeline
//! and keeps them in the project (`[[note]]`, `Project::notes`, the same
//! notes AI ASSIST adds).
use crate::pdf::{self, Column, Font, Layout};
use crate::toml::{num, quote, Table};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- notes

/// A note for the job, at a time or not: from a client's feedback sheet,
/// typed, or added by AI ASSIST (a special request from a brief).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    /// The song (from 1); 0: the whole release, its times on the album.
    pub track: usize,
    /// Seconds into the song (None: about the whole song).
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub text: String,
    /// Where it came from ("client v2").
    pub source: String,
    /// Dealt with.
    pub done: bool,
}

impl Note {
    /// "1:42", "0:24-0:31" or "" (the whole song).
    pub fn when(&self) -> String {
        match (self.start, self.end) {
            (Some(a), Some(b)) => format!("{}-{}", clock(a), clock(b)),
            (Some(a), None) => clock(a),
            _ => String::new(),
        }
    }

    pub fn to_toml(&self) -> String {
        let mut o = String::from("\n[[note]]\n");
        o.push_str(&format!("track = {}\n", self.track));
        if let Some(s) = self.start {
            o.push_str(&format!("start = {}\n", num(s)));
        }
        if let Some(e) = self.end {
            o.push_str(&format!("end = {}\n", num(e)));
        }
        o.push_str(&format!("text = {}\n", quote(&self.text)));
        if !self.source.is_empty() {
            o.push_str(&format!("source = {}\n", quote(&self.source)));
        }
        if self.done {
            o.push_str("done = true\n");
        }
        o
    }

    pub fn from_table(t: &Table) -> Note {
        let f = |k: &str| t.get(k).and_then(|v| v.as_f64());
        Note {
            track: t.num("track", 0.0).max(0.0) as usize,
            start: f("start"),
            end: f("end"),
            text: t.str("text"),
            source: t.str("source"),
            done: t.bool("done", false),
        }
    }
}

/// "1:42" or "1:02:03" (whole seconds; tenths when not whole).
pub fn clock(s: f64) -> String {
    let s = s.max(0.0);
    let tenths = ((s * 10.0).round() as u64) % 10;
    let whole = (s * 10.0).round() as u64 / 10;
    let (h, m, sec) = (whole / 3600, (whole / 60) % 60, whole % 60);
    let mut o = if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    };
    if tenths != 0 {
        o.push_str(&format!(".{tenths}"));
    }
    o
}

/// A time as people write it: "1:42", "01:42", "1:42.5", "1:02:03",
/// "@1:42". The length of the text read and the seconds.
fn time_at(s: &str) -> Option<(usize, f64)> {
    let b = s.as_bytes();
    let mut i = 0;
    if b.first() == Some(&b'@') {
        i = 1;
    }
    let mut parts: Vec<u64> = Vec::new();
    let mut digits = 0;
    let mut cur = 0u64;
    let start = i;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_digit() {
            cur = cur.saturating_mul(10) + (c - b'0') as u64;
            digits += 1;
            i += 1;
        } else if c == b':' && digits > 0 && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
            parts.push(cur);
            cur = 0;
            digits = 0;
            i += 1;
        } else {
            break;
        }
    }
    if digits == 0 || parts.is_empty() || parts.len() > 2 || i == start {
        return None;
    }
    // Seconds (and minutes under hours) are two digits.
    if digits != 2 {
        return None;
    }
    parts.push(cur);
    let mut frac = 0.0;
    if i + 1 < b.len() && (b[i] == b'.' || b[i] == b',') && b[i + 1].is_ascii_digit() {
        let mut j = i + 1;
        let mut scale = 0.1;
        while j < b.len() && b[j].is_ascii_digit() {
            frac += (b[j] - b'0') as f64 * scale;
            scale *= 0.1;
            j += 1;
        }
        i = j;
    }
    // A time is followed by a space, a separator or the end.
    if let Some(&c) = b.get(i) {
        if c.is_ascii_alphanumeric() {
            return None;
        }
    }
    let secs = match parts.as_slice() {
        [m, s] if *s < 60 => (*m * 60 + *s) as f64,
        [h, m, s] if *s < 60 && *m < 60 => (*h * 3600 + *m * 60 + *s) as f64,
        _ => return None,
    };
    Some((i, secs + frac))
}

/// A range's separator after a time: "-", an en or em dash, "to", "until".
fn range_sep(s: &str) -> Option<usize> {
    let t = s.trim_start();
    let skip = s.len() - t.len();
    for sep in ["-", "\u{2013}", "\u{2014}", "to ", "until "] {
        if let Some(rest) = t.strip_prefix(sep) {
            let r = rest.trim_start();
            if time_at(r).is_some() {
                return Some(skip + sep.len() + (rest.len() - r.len()));
            }
        }
    }
    None
}

/// The first time (or range) in a line: (from, to, start, end of the
/// matched text).
fn find_time(line: &str) -> Option<(f64, Option<f64>, usize, usize)> {
    let mut at = 0;
    while at < line.len() {
        if line.is_char_boundary(at) {
            let prev_ok = at == 0
                || !line[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == ':' || c == '.');
            if prev_ok {
                if let Some((n, a)) = time_at(&line[at..]) {
                    let mut end = at + n;
                    let mut b = None;
                    if let Some(k) = range_sep(&line[end..]) {
                        if let Some((m, t)) = time_at(&line[end + k..]) {
                            b = Some(t.max(a));
                            end += k + m;
                        }
                    }
                    return Some((a, b, at, end));
                }
            }
        }
        at += 1;
    }
    None
}

/// A section header: "[2]", "[2] Blood for the Countess", "Track 2",
/// "Song 2:", "2. Blood for the Countess", a song's title alone, or
/// "[ALL]" (the whole release: 0).
fn header(line: &str, titles: &[String]) -> Option<usize> {
    let t = line.trim();
    if let Some(rest) = t.strip_prefix('[') {
        let (inner, _) = rest.split_once(']')?;
        let inner = inner.trim();
        if inner.eq_ignore_ascii_case("all") || inner == "0" {
            return Some(0);
        }
        return inner.parse::<usize>().ok().filter(|&n| n >= 1);
    }
    let low = t.to_lowercase();
    for word in ["track ", "song ", "spar ", "låt "] {
        if let Some(rest) = low.strip_prefix(word) {
            let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            let after = rest[n.len()..].trim_start();
            if !n.is_empty() && (after.is_empty() || after.starts_with([':', '-', '.', ')'])) {
                // "Track 2: 1:42 too loud" is a comment, not a header.
                if find_time(after.trim_start_matches([':', '-', '.', ')'])).is_none() {
                    return n.parse().ok();
                }
            }
        }
    }
    let folded = |s: &str| ascii(s).to_lowercase();
    let bare = t
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .trim_start_matches(['.', ')', ' '])
        .trim();
    let num_prefix: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    for (k, title) in titles.iter().enumerate() {
        if !title.trim().is_empty()
            && folded(bare) == folded(title.trim())
            && (num_prefix.is_empty() || num_prefix.parse::<usize>().ok() == Some(k + 1))
        {
            return Some(k + 1);
        }
    }
    None
}

/// The comments of a filled-in feedback sheet (or any text): every line
/// with a time becomes a note at that time; a line without one under a
/// song is a note about the whole song. Lines starting with # and the
/// sheet's own headers are skipped. Before any song header, a release of
/// one song puts the comments on it, a longer one on the album's times.
/// Times past the end of a song are kept (the note says so).
pub fn parse_feedback(text: &str, titles: &[String], lengths: &[f64], source: &str) -> Vec<Note> {
    let mut out = Vec::new();
    let mut track = if titles.len() == 1 { 1 } else { 0 };
    for raw in text.lines() {
        let line = raw.trim().trim_start_matches(['*', '>', '\u{2022}']).trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(n) = header(line, titles) {
            track = n.min(titles.len());
            // "[2] Blood for the Countess 1:42 too loud": a comment on the
            // header's line too.
            // The sheet's own "(1:42)" after the title is the song's length.
            if let Some(rest) = line.strip_prefix('[').and_then(|r| r.split_once(']')) {
                let title = titles
                    .get(n.wrapping_sub(1))
                    .map(|t| t.trim())
                    .unwrap_or("");
                let rest = without_parens(&rest.1.replacen(title, "", 1));
                if let Some((a, b, s, e)) = find_time(&rest) {
                    let words = join_words(&rest[..s], &rest[e..]);
                    push(&mut out, track, Some(a), b, &words, source, lengths);
                }
            }
            continue;
        }
        match find_time(line) {
            Some((a, b, s, e)) => {
                let words = join_words(&line[..s], &line[e..]);
                push(&mut out, track, Some(a), b, &words, source, lengths);
            }
            None => push(&mut out, track, None, None, line, source, lengths),
        }
    }
    out
}

/// Text in parentheses taken out ("Song (1:42)" -> "Song ").
fn without_parens(s: &str) -> String {
    let mut o = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            c if depth == 0 => o.push(c),
            _ => {}
        }
    }
    o
}

/// The words around a time: "the guitars at" + "are harsh" -> "the
/// guitars are harsh" (a dangling "at" or "around" goes).
fn join_words(before: &str, after: &str) -> String {
    let mut b = before.trim_end().to_string();
    for tail in [" at", " around", " vid", " från", " kring"] {
        let lower = b.to_lowercase();
        if lower.ends_with(tail) || lower == tail.trim_start() {
            let cut = b.len() - tail.trim_start().len();
            b = b[..cut].trim_end().to_string();
            break;
        }
    }
    let joined = format!("{b} {}", after.trim_start());
    joined.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn push(
    out: &mut Vec<Note>,
    track: usize,
    start: Option<f64>,
    end: Option<f64>,
    words: &str,
    source: &str,
    lengths: &[f64],
) {
    let text = words
        .trim()
        .trim_start_matches([':', '-', ',', '\u{2013}', '\u{2014}'])
        .trim()
        .to_string();
    let text = text.trim_end_matches([':', ',', '-']).trim().to_string();
    if text.is_empty() && start.is_none() {
        return;
    }
    let mut text = if text.is_empty() {
        "(no words)".to_string()
    } else {
        text
    };
    if let (Some(s), Some(len)) = (start, track.checked_sub(1).and_then(|k| lengths.get(k))) {
        if s > *len + 0.5 {
            text.push_str(&format!(" (past the song's end at {})", clock(*len)));
        }
    }
    out.push(Note {
        track,
        start,
        end,
        text,
        source: source.to_string(),
        done: false,
    });
}

// ---------------------------------------------------------------- names

/// Plain ASCII for a name: accented Latin letters lose their marks
/// ("Čachtice" -> "Cachtice", "Ångest" -> "Angest"), ligatures and a few
/// letters are spelled out (ß ss, æ ae, ø o, þ th), other characters go.
pub fn ascii(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii() {
            o.push(c);
            continue;
        }
        let r: &str = match c {
            'À'..='Å' | 'Ā' | 'Ă' | 'Ą' | 'Ǎ' => "A",
            'à'..='å' | 'ā' | 'ă' | 'ą' | 'ǎ' | 'ª' => "a",
            'Æ' => "AE",
            'æ' => "ae",
            'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => "C",
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
            'Ð' | 'Ď' | 'Đ' => "D",
            'ð' | 'ď' | 'đ' => "d",
            'È'..='Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => "E",
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
            'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => "G",
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
            'Ĥ' | 'Ħ' => "H",
            'ĥ' | 'ħ' => "h",
            'Ì'..='Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => "I",
            'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
            'Ĵ' => "J",
            'ĵ' => "j",
            'Ķ' => "K",
            'ķ' => "k",
            'Ĺ' | 'Ļ' | 'Ľ' | 'Ŀ' | 'Ł' => "L",
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
            'Ñ' | 'Ń' | 'Ņ' | 'Ň' => "N",
            'ñ' | 'ń' | 'ņ' | 'ň' => "n",
            'Ò'..='Ö' | 'Ø' | 'Ō' | 'Ŏ' | 'Ő' => "O",
            'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'º' => "o",
            'Œ' => "OE",
            'œ' => "oe",
            'Ŕ' | 'Ŗ' | 'Ř' => "R",
            'ŕ' | 'ŗ' | 'ř' => "r",
            'Ś' | 'Ŝ' | 'Ş' | 'Š' | 'Ș' => "S",
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
            'ß' => "ss",
            'Ţ' | 'Ť' | 'Ŧ' | 'Ț' => "T",
            'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
            'Þ' => "TH",
            'þ' => "th",
            'Ù'..='Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => "U",
            'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
            'Ŵ' => "W",
            'ŵ' => "w",
            'Ý' | 'Ÿ' | 'Ŷ' => "Y",
            'ý' | 'ÿ' | 'ŷ' => "y",
            'Ź' | 'Ż' | 'Ž' => "Z",
            'ź' | 'ż' | 'ž' => "z",
            '\u{2018}' | '\u{2019}' => "'",
            '\u{201c}' | '\u{201d}' => "\"",
            '\u{2013}' | '\u{2014}' => "-",
            '\u{2026}' => "...",
            c if c.is_whitespace() => " ",
            _ => "",
        };
        o.push_str(r);
    }
    o
}

/// A safe file or folder name part: ASCII letters, digits and `-`, words
/// joined by `_` ("The Hill of Čachtice" -> "The_Hill_of_Cachtice"), at
/// most 60 characters, never empty.
pub fn safe_name(s: &str) -> String {
    let a = ascii(s);
    let words: Vec<String> = a
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '\''))
        .map(|w| w.replace('\'', ""))
        .filter(|w| !w.is_empty() && w.chars().any(|c| c.is_ascii_alphanumeric()))
        .collect();
    let mut o = String::new();
    for w in words {
        if o.len() + w.len() + 1 > 60 {
            break;
        }
        if !o.is_empty() {
            o.push('_');
        }
        o.push_str(w.trim_matches('-'));
    }
    if o.is_empty() {
        "Untitled".into()
    } else {
        o
    }
}

/// Text for the PDF: WinAnsi characters kept (å, ä, ö, é...), the rest
/// as plain ASCII ("Č" -> "C").
fn pdf_text(s: &str) -> String {
    s.chars()
        .map(|c| {
            if pdf::winansi(c).is_some() {
                c.to_string()
            } else {
                ascii(&c.to_string())
            }
        })
        .collect()
}

// ---------------------------------------------------------------- the package

/// One song of the package.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClientTrack {
    pub number: usize,
    pub title: String,
    pub seconds: f64,
    pub lufs: f32,
    pub true_peak: f32,
    pub plr: f32,
    /// The preview's name in the package.
    pub file: String,
    /// How it joins the song before ("2.0 s gap", "no gap", "3.0 s
    /// crossfade"); empty for the first.
    pub join: String,
}

/// The release and the version the package is of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClientInfo {
    pub artist: String,
    pub title: String,
    /// "EP", "Album", "Single".
    pub kind: String,
    pub year: String,
    /// The version sent ("v2") and its note.
    pub version: String,
    pub version_note: String,
    /// Every version so far: (label, created, note), oldest first.
    pub history: Vec<(String, String, String)>,
    pub created: String,
    /// "MP3 320 kbit/s" or "MP3 V0".
    pub format: String,
    /// Where it goes ("Bandcamp", "12-inch vinyl", ...).
    pub destinations: Vec<String>,
    /// Extra things to listen for (the job's own).
    pub listen_for: Vec<String>,
    pub tracks: Vec<ClientTrack>,
}

/// The package folder's name: "Funeral_Curse-Nacht-v2-client".
pub fn folder_name(info: &ClientInfo) -> String {
    let mut parts = Vec::new();
    if !info.artist.trim().is_empty() {
        parts.push(safe_name(&info.artist));
    }
    parts.push(safe_name(&info.title));
    if !info.version.is_empty() {
        parts.push(safe_name(&info.version));
    }
    parts.push("client".into());
    parts.join("-")
}

/// A preview's name: "01_The_Hill_of_Cachtice.mp3".
pub fn track_file(number: usize, title: &str) -> String {
    format!("{number:02}_{}.mp3", safe_name(title))
}

fn mmss(s: f64) -> String {
    let t = s.max(0.0).round() as u64;
    format!("{}:{:02}", t / 60, t % 60)
}

fn total(info: &ClientInfo) -> f64 {
    info.tracks.iter().map(|t| t.seconds).sum()
}

/// The album's loudness and highest true peak.
fn album_level(info: &ClientInfo) -> (f32, f32) {
    let v: Vec<(f32, f64)> = info.tracks.iter().map(|t| (t.lufs, t.seconds)).collect();
    let tp = info
        .tracks
        .iter()
        .map(|t| t.true_peak)
        .fold(f32::NEG_INFINITY, f32::max);
    (crate::deliver::album_loudness(&v), tp)
}

/// What to listen for: the usual things, then the job's own.
pub fn listen_lines(info: &ClientInfo) -> Vec<String> {
    let mut v = vec![
        "Play it on what you know best: your speakers, earbuds, a car. Listen at a level you like, not as loud as it goes.".to_string(),
        "The balance: are the vocals, guitars, bass and drums where you want them?".into(),
        "The low end on small speakers, and whether it booms on big ones.".into(),
        "Harsh or sharp spots (cymbals, S sounds), and anything that tires the ears.".into(),
        "The level from song to song when you play the release from the top.".into(),
    ];
    for t in info.tracks.iter().skip(1) {
        if t.join.starts_with("no gap") || t.join.contains("crossfade") {
            v.push(format!(
                "The join into {} {} ({}): smooth, no click, nothing cut.",
                t.number, t.title, t.join
            ));
        }
    }
    v.extend(info.listen_for.iter().cloned());
    v
}

/// `Summary.txt`.
pub fn summary_text(info: &ClientInfo) -> String {
    let mut o = String::new();
    let head = format!(
        "{}{} ({}{})",
        if info.artist.is_empty() {
            String::new()
        } else {
            format!("{}: ", info.artist)
        },
        info.title,
        info.kind,
        if info.year.is_empty() {
            String::new()
        } else {
            format!(", {}", info.year)
        }
    );
    o.push_str(&head);
    o.push('\n');
    o.push_str(&"=".repeat(head.chars().count()));
    o.push_str(&format!(
        "\n\nMaster {} for listening, {}. Made with NIRUMASTERLAB.\n",
        info.version, info.created
    ));
    if !info.version_note.is_empty() {
        o.push_str(&format!("What changed: {}\n", info.version_note));
    }
    o.push_str(&format!(
        "The files are {} previews. The final masters are made from the same settings.\n",
        info.format
    ));
    if !info.destinations.is_empty() {
        o.push_str(&format!("Made for: {}.\n", info.destinations.join(", ")));
    }
    o.push_str("\nTRACKS\n\n");
    for t in &info.tracks {
        o.push_str(&format!(
            "{:>2}  {:<40} {:>6}   {:>6.1} LUFS  {:>5.1} dBTP  {}\n",
            t.number,
            t.title,
            mmss(t.seconds),
            t.lufs,
            t.true_peak,
            t.file
        ));
    }
    o.push_str(&format!(
        "\n    Total {}  ({} songs)\n",
        mmss(total(info)),
        info.tracks.len()
    ));
    let (lufs, tp) = album_level(info);
    o.push_str("\nLOUDNESS ON THE PLATFORMS\n\n");
    o.push_str(&format!(
        "The release plays at about {lufs:.1} LUFS with its highest peak at {tp:.1} dBTP.\n"
    ));
    for p in crate::deliver::STREAMING.iter() {
        o.push_str(&format!("* {}\n", p.sentence(lufs, tp, true)));
    }
    o.push_str("(Approximate: the platforms change their rules now and then.)\n");
    o.push_str("\nWHAT TO LISTEN FOR\n\n");
    for l in listen_lines(info) {
        o.push_str(&format!("* {l}\n"));
    }
    if !info.history.is_empty() {
        o.push_str("\nVERSIONS\n\n");
        for (label, created, note) in &info.history {
            o.push_str(&format!(
                "{label:<4} {created}  {}\n",
                if note.is_empty() { "-" } else { note }
            ));
        }
    }
    o.push_str(
        "\nFEEDBACK\n\nWrite your comments in Feedback.txt under each song, one per line with a time \
         (\"1:42 too loud\", \"0:24-0:31 bells too quiet\"), and send it back.\n",
    );
    o
}

/// `Summary.pdf`: the same as the text, laid out on A4.
pub fn summary_pdf(info: &ClientInfo) -> Vec<u8> {
    let t = |s: &str| pdf_text(s);
    let mut l = Layout::new(&t(&format!(
        "{} - {} {}",
        info.artist, info.title, info.version
    )));
    l.pdf.set_info(
        &t(&format!("{} {}", info.title, info.version)),
        &t(&info.artist),
        "Master for listening",
        &info.created,
    );
    l.title(&t(&format!(
        "{}: {} ({})",
        info.artist, info.title, info.kind
    )));
    let mut kv = vec![
        ("Version".to_string(), t(&info.version)),
        ("Made".to_string(), info.created.clone()),
        ("Files".to_string(), info.format.clone()),
    ];
    if !info.version_note.is_empty() {
        kv.push(("What changed".into(), t(&info.version_note)));
    }
    if !info.destinations.is_empty() {
        kv.push(("Made for".into(), t(&info.destinations.join(", "))));
    }
    l.key_values(&kv, 90.0);
    l.heading("Tracks");
    let cols = [
        Column::new("#", 22.0, pdf::Align::Right),
        Column::new("Title", 230.0, pdf::Align::Left),
        Column::new("Time", 50.0, pdf::Align::Right),
        Column::new("LUFS", 50.0, pdf::Align::Right),
        Column::new("dBTP", 50.0, pdf::Align::Right),
        Column::new("Join", 93.0, pdf::Align::Left),
    ];
    let rows: Vec<Vec<String>> = info
        .tracks
        .iter()
        .map(|x| {
            vec![
                x.number.to_string(),
                t(&x.title),
                mmss(x.seconds),
                format!("{:.1}", x.lufs),
                format!("{:.1}", x.true_peak),
                x.join.clone(),
            ]
        })
        .collect();
    l.table(&cols, &rows);
    l.paragraph(
        &format!("Total {} ({} songs)", mmss(total(info)), info.tracks.len()),
        Font::Helvetica,
        9.5,
    );
    let (lufs, tp) = album_level(info);
    l.heading("Loudness on the platforms");
    l.paragraph(
        &format!(
            "The release plays at about {lufs:.1} LUFS with its highest peak at {tp:.1} dBTP."
        ),
        Font::Helvetica,
        9.5,
    );
    for p in crate::deliver::STREAMING.iter() {
        l.paragraph(
            &format!("- {}", p.sentence(lufs, tp, true)),
            Font::Helvetica,
            9.5,
        );
    }
    l.heading("What to listen for");
    for x in listen_lines(info) {
        l.paragraph(&format!("- {}", t(&x)), Font::Helvetica, 9.5);
    }
    if !info.history.is_empty() {
        l.heading("Versions");
        let rows: Vec<(String, String)> = info
            .history
            .iter()
            .map(|(a, b, c)| (a.clone(), t(&format!("{b}  {c}"))))
            .collect();
        l.key_values(&rows, 40.0);
    }
    l.heading("Feedback");
    l.paragraph(
        "Write your comments in Feedback.txt under each song, one per line with a time (\"1:42 too loud\", \"0:24-0:31 bells too quiet\"), and send it back.",
        Font::Helvetica,
        9.5,
    );
    l.finish()
}

/// `Feedback.txt`: the sheet the client fills in.
pub fn feedback_sheet(info: &ClientInfo) -> String {
    let mut o = format!(
        "# FEEDBACK: {}, {} ({}), master {} of {}\n",
        info.artist, info.title, info.kind, info.version, info.created
    );
    o.push_str(
        "#\n\
         # Write one comment per line under the song it is about: a time\n\
         # (minutes:seconds, as your player shows it) or a range, then what\n\
         # you hear. A line without a time is about the whole song.\n\
         #\n\
         #   1:42 too loud\n\
         #   0:24-0:31 bells too quiet\n\
         #   a bit dark overall\n\
         #\n\
         # Lines starting with # are skipped. Save the file as plain text\n\
         # and send it back as it is.\n",
    );
    for t in &info.tracks {
        o.push_str(&format!(
            "\n[{}] {} ({})\n\n",
            t.number,
            t.title,
            mmss(t.seconds)
        ));
    }
    o.push_str("\n[ALL] The whole release\n\n");
    o
}

// ---------------------------------------------------------------- zip

/// CRC-32 (IEEE 802.3), as zip uses it.
pub fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *e = c;
        }
        t
    });
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = t[((c ^ b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

/// MS-DOS time and date of "2026-12-28 14:05" (1980-01-01 when unreadable).
fn dos_time(created: &str) -> (u16, u16) {
    let n: Vec<u32> = created
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    match n.as_slice() {
        [y, mo, d, h, mi, ..] if *y >= 1980 && (1..=12).contains(mo) && (1..=31).contains(d) => (
            ((*h as u16) << 11) | ((*mi as u16) << 5),
            (((*y - 1980) as u16) << 9) | ((*mo as u16) << 5) | *d as u16,
        ),
        _ => (0, (1 << 5) | 1),
    }
}

/// A zip archive of files, stored (MP3 and PDF do not shrink), names in
/// ASCII, every file under the folder `root`.
pub fn zip(root: &str, files: &[(String, Vec<u8>)], created: &str) -> Vec<u8> {
    let (time, date) = dos_time(created);
    let mut out = Vec::new();
    let mut central = Vec::new();
    let le16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    for (name, data) in files {
        let full = format!("{root}/{name}");
        let crc = crc32(data);
        let offset = out.len() as u32;
        le32(&mut out, 0x0403_4b50);
        le16(&mut out, 10);
        le16(&mut out, 0);
        le16(&mut out, 0);
        le16(&mut out, time);
        le16(&mut out, date);
        le32(&mut out, crc);
        le32(&mut out, data.len() as u32);
        le32(&mut out, data.len() as u32);
        le16(&mut out, full.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(full.as_bytes());
        out.extend_from_slice(data);
        le32(&mut central, 0x0201_4b50);
        le16(&mut central, 0x031e);
        le16(&mut central, 10);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, time);
        le16(&mut central, date);
        le32(&mut central, crc);
        le32(&mut central, data.len() as u32);
        le32(&mut central, data.len() as u32);
        le16(&mut central, full.len() as u16);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        // A regular file, rw-r--r--.
        le32(&mut central, 0o100644 << 16);
        le32(&mut central, offset);
        central.extend_from_slice(full.as_bytes());
    }
    let cd_offset = out.len() as u32;
    let cd_len = central.len() as u32;
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4b50);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, files.len() as u16);
    le16(&mut out, files.len() as u16);
    le32(&mut out, cd_len);
    le32(&mut out, cd_offset);
    le16(&mut out, 0);
    out
}

/// The package's files in order (previews, then the papers).
pub fn file_names(info: &ClientInfo) -> Vec<String> {
    let mut v: Vec<String> = info.tracks.iter().map(|t| t.file.clone()).collect();
    v.extend(["Summary.txt", "Summary.pdf", "Feedback.txt"].map(String::from));
    v
}

/// What was made.
#[derive(Clone, Debug)]
pub struct Made {
    pub folder: PathBuf,
    pub zip: PathBuf,
    pub files: Vec<String>,
}

/// Write the package into `parent`: the folder (an old one of the same
/// version replaced) and its .zip beside it. `encode(track, out)` makes a
/// track's preview (the caller's MP3 encoder).
pub fn write(
    parent: &Path,
    info: &ClientInfo,
    encode: &dyn Fn(&ClientTrack, &Path) -> Result<(), String>,
) -> Result<Made, String> {
    let name = folder_name(info);
    let dir = parent.join(&name);
    let part = parent.join(format!(".{name}.part"));
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part).map_err(|e| format!("cannot make {}: {e}", part.display()))?;
    let res = (|| -> Result<(), String> {
        for t in &info.tracks {
            encode(t, &part.join(&t.file))?;
        }
        let w = |n: &str, b: &[u8]| {
            std::fs::write(part.join(n), b).map_err(|e| format!("cannot write {n}: {e}"))
        };
        w("Summary.txt", summary_text(info).as_bytes())?;
        w("Summary.pdf", &summary_pdf(info))?;
        w("Feedback.txt", feedback_sheet(info).as_bytes())
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&part);
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&part, &dir).map_err(|e| format!("cannot move the package: {e}"))?;
    let files = file_names(info);
    let mut data = Vec::new();
    for f in &files {
        let b = std::fs::read(dir.join(f)).map_err(|e| format!("cannot read {f}: {e}"))?;
        data.push((f.clone(), b));
    }
    let zip_path = parent.join(format!("{name}.zip"));
    std::fs::write(&zip_path, zip(&name, &data, &info.created))
        .map_err(|e| format!("cannot write the zip: {e}"))?;
    Ok(Made {
        folder: dir,
        zip: zip_path,
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLES: [&str; 4] = [
        "The Hill of Čachtice",
        "Blood for the Countess",
        "Nacht und Nebel",
        "The Black Mist",
    ];

    fn info() -> ClientInfo {
        let lens = [102.477, 241.3, 60.95, 318.2];
        ClientInfo {
            artist: "Funeral Curse".into(),
            title: "Nacht".into(),
            kind: "EP".into(),
            year: "2026".into(),
            version: "v2".into(),
            version_note: "less harsh, joins smoother".into(),
            history: vec![
                (
                    "v1".into(),
                    "2026-12-27 21:10".into(),
                    "first master".into(),
                ),
                (
                    "v2".into(),
                    "2026-12-28 10:05".into(),
                    "less harsh, joins smoother".into(),
                ),
            ],
            created: "2026-12-28 10:05".into(),
            format: "MP3 320 kbit/s".into(),
            destinations: vec!["Bandcamp".into(), "12-inch vinyl".into(), "Cassette".into()],
            listen_for: vec!["The new de-esser on the vocals of song 2.".into()],
            tracks: TITLES
                .iter()
                .enumerate()
                .map(|(i, t)| ClientTrack {
                    number: i + 1,
                    title: t.to_string(),
                    seconds: lens[i],
                    lufs: -11.0 - i as f32 * 0.3,
                    true_peak: -1.2,
                    plr: 10.0,
                    file: track_file(i + 1, t),
                    join: match i {
                        0 => String::new(),
                        1 => "no gap".into(),
                        2 => "2.0 s gap".into(),
                        _ => "no gap".into(),
                    },
                })
                .collect(),
        }
    }

    #[test]
    fn names_are_safe_ascii() {
        assert_eq!(safe_name("The Hill of Čachtice"), "The_Hill_of_Cachtice");
        assert_eq!(safe_name("Ångest & Död / Själ?"), "Angest_Dod_Sjal");
        assert_eq!(safe_name("Straße: Þórr's Œuvre"), "Strasse_THorrs_OEuvre");
        assert_eq!(safe_name("???"), "Untitled");
        assert_eq!(track_file(1, TITLES[0]), "01_The_Hill_of_Cachtice.mp3");
        assert_eq!(folder_name(&info()), "Funeral_Curse-Nacht-v2-client");
        assert!(safe_name(&"Long ".repeat(40)).len() <= 60);
        for n in file_names(&info()) {
            assert!(
                n.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')),
                "{n}"
            );
        }
    }

    #[test]
    fn the_summary_says_what_the_client_needs() {
        let i = info();
        let s = summary_text(&i);
        for want in [
            "Funeral Curse: Nacht (EP, 2026)",
            "Master v2",
            "What changed: less harsh, joins smoother",
            "MP3 320 kbit/s",
            "Bandcamp, 12-inch vinyl, Cassette",
            "The Hill of Čachtice",
            "1:42",
            "01_The_Hill_of_Cachtice.mp3",
            "Total 12:03",
            "Spotify turns the album down",
            "Apple Music",
            "WHAT TO LISTEN FOR",
            "The join into 2 Blood for the Countess (no gap)",
            "The new de-esser",
            "v1   2026-12-27 21:10  first master",
            "Feedback.txt",
        ] {
            assert!(s.contains(want), "missing {want:?} in\n{s}");
        }
        // No long dashes in what we write.
        assert!(!s.contains('\u{2013}') && !s.contains('\u{2014}'));
        let pdf = summary_pdf(&i);
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n") || pdf.ends_with(b"%%EOF"));
        let sheet = feedback_sheet(&i);
        assert!(sheet.contains("[1] The Hill of Čachtice (1:42)"));
        assert!(sheet.contains("[4] The Black Mist (5:18)"));
        assert!(sheet.contains("[ALL] The whole release"));
        // The empty sheet gives no notes.
        let titles: Vec<String> = TITLES.iter().map(|s| s.to_string()).collect();
        assert!(parse_feedback(&sheet, &titles, &[], "client").is_empty());
    }

    #[test]
    fn feedback_lines_become_notes_at_their_times() {
        let titles: Vec<String> = TITLES.iter().map(|s| s.to_string()).collect();
        let lens = [102.477, 241.3, 60.95, 318.2];
        let filled = "# FEEDBACK: Funeral Curse\n\
            \n\
            [1] The Hill of Čachtice (1:42)\n\
            1:42 too loud\n\
            0:24-0:31 bells too quiet\n\
            a bit dark overall\n\
            \n\
            [2] Blood for the Countess (4:01)\n\
            - 2:05.5 snare pokes out\n\
            the guitars at 3:10 are harsh\n\
            1:00 \u{2013} 1:20: vocals buried\n\
            \n\
            Track 4\n\
            @0:07 click?\n\
            6:00 fade too long\n\
            [ALL] The whole release\n\
            louder please\n";
        let n = parse_feedback(filled, &titles, &lens, "client v2");
        let got: Vec<(usize, Option<f64>, Option<f64>, &str)> = n
            .iter()
            .map(|x| (x.track, x.start, x.end, x.text.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                (1, Some(102.0), None, "too loud"),
                (1, Some(24.0), Some(31.0), "bells too quiet"),
                (1, None, None, "a bit dark overall"),
                (2, Some(125.5), None, "snare pokes out"),
                (2, Some(190.0), None, "the guitars are harsh"),
                (2, Some(60.0), Some(80.0), "vocals buried"),
                (4, Some(7.0), None, "click?"),
                (
                    4,
                    Some(360.0),
                    None,
                    "fade too long (past the song's end at 5:18.2)"
                ),
                (0, None, None, "louder please"),
            ]
        );
        assert!(n.iter().all(|x| x.source == "client v2" && !x.done));
        assert_eq!(n[1].when(), "0:24-0:31");
        assert_eq!(n[3].when(), "2:05.5");
        // One song: no header needed. Several, none given: album times.
        let one = parse_feedback("1:42 too loud", &titles[..1], &[], "c");
        assert_eq!((one[0].track, one[0].start), (1, Some(102.0)));
        let all = parse_feedback("12:03 the end rings", &titles, &lens, "c");
        assert_eq!((all[0].track, all[0].start), (0, Some(723.0)));
        // A title alone is a header too, accents or not.
        let t = parse_feedback("3. Nacht und Nebel\n0:10 hiss", &titles, &lens, "c");
        assert_eq!((t.len(), t[0].track, t[0].start), (1, 3, Some(10.0)));
        let t = parse_feedback("The Hill of Cachtice\n0:10 hiss", &titles, &lens, "c");
        assert_eq!((t[0].track, t[0].start), (1, Some(10.0)));
        // Not times: years, scores, ratios.
        let x = parse_feedback("[1]\nmixed in 2026, 4:3 ratio is fine", &titles, &lens, "c");
        assert_eq!(x[0].start, None);
        // Notes survive the project file.
        let toml: String = n.iter().map(|x| x.to_toml()).collect();
        let doc = crate::toml::parse(&toml).unwrap();
        let back: Vec<Note> = doc
            .array("note")
            .into_iter()
            .map(Note::from_table)
            .collect();
        assert_eq!(back, n);
    }

    #[test]
    fn clock_reads_back() {
        for (s, want) in [
            (0.0, "0:00"),
            (102.0, "1:42"),
            (125.5, "2:05.5"),
            (3723.0, "1:02:03"),
        ] {
            assert_eq!(clock(s), want);
            assert_eq!(time_at(want).map(|x| x.1), Some(s));
        }
        assert_eq!(time_at("1:2"), None);
        assert_eq!(time_at("1:60"), None);
        assert_eq!(time_at("1:42pm"), None);
    }

    #[test]
    fn the_package_has_every_file_and_a_valid_zip() {
        let dir = std::env::temp_dir().join(format!("nmlab-client-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let i = info();
        // A stand-in encoder (the app uses lame or ffmpeg).
        let made = write(&dir, &i, &|t, out| {
            std::fs::write(out, format!("ID3 {}", t.title)).map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(made.folder, dir.join("Funeral_Curse-Nacht-v2-client"));
        assert_eq!(made.zip, dir.join("Funeral_Curse-Nacht-v2-client.zip"));
        let mut listed: Vec<String> = std::fs::read_dir(&made.folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        listed.sort();
        assert_eq!(
            listed,
            vec![
                "01_The_Hill_of_Cachtice.mp3",
                "02_Blood_for_the_Countess.mp3",
                "03_Nacht_und_Nebel.mp3",
                "04_The_Black_Mist.mp3",
                "Feedback.txt",
                "Summary.pdf",
                "Summary.txt",
            ]
        );
        // The zip: every file stored whole, CRCs right, the central
        // directory and its end record where they say.
        let z = std::fs::read(&made.zip).unwrap();
        let eocd = z.len() - 22;
        assert_eq!(&z[eocd..eocd + 4], &[0x50, 0x4b, 0x05, 0x06]);
        let count = u16::from_le_bytes([z[eocd + 10], z[eocd + 11]]) as usize;
        assert_eq!(count, 7);
        let cd = u32::from_le_bytes(z[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
        let mut at = cd;
        for name in &made.files {
            assert_eq!(&z[at..at + 4], &[0x50, 0x4b, 0x01, 0x02]);
            let crc = u32::from_le_bytes(z[at + 16..at + 20].try_into().unwrap());
            let size = u32::from_le_bytes(z[at + 20..at + 24].try_into().unwrap()) as usize;
            let nlen = u16::from_le_bytes([z[at + 28], z[at + 29]]) as usize;
            let off = u32::from_le_bytes(z[at + 42..at + 46].try_into().unwrap()) as usize;
            let full = std::str::from_utf8(&z[at + 46..at + 46 + nlen]).unwrap();
            assert_eq!(full, format!("Funeral_Curse-Nacht-v2-client/{name}"));
            let lnlen = u16::from_le_bytes([z[off + 26], z[off + 27]]) as usize;
            let data = &z[off + 30 + lnlen..off + 30 + lnlen + size];
            assert_eq!(data, std::fs::read(made.folder.join(name)).unwrap());
            assert_eq!(crc, crc32(data));
            at += 46 + nlen;
        }
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        // unzip agrees, where it is installed.
        if let Ok(o) = std::process::Command::new("unzip")
            .arg("-t")
            .arg(&made.zip)
            .output()
        {
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
        }
        // A second package of the same version replaces the first.
        let again = write(&dir, &i, &|_, out| {
            std::fs::write(out, b"x").map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(
            std::fs::read(again.folder.join(&i.tracks[0].file)).unwrap(),
            b"x"
        );
        // A failed encode leaves nothing half made.
        let mut j = i.clone();
        j.version = "v3".into();
        assert!(write(&dir, &j, &|_, _| Err("no encoder".into())).is_err());
        assert!(!dir.join("Funeral_Curse-Nacht-v3-client").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

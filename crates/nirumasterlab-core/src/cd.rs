//! The audio CD model: sector maths, Red Book checks, ISRC and UPC/EAN
//! validation and a CUE sheet writer.
//!
//! # Image layout
//!
//! Sector 0 is the first sector of the audio image, and it is also disc time
//! 00:00:00 (track 1 index 0). The image always starts with track 1's
//! mandatory pregap of [`FIRST_PREGAP`] sectors (2 seconds) of digital
//! silence, so track 1 index 1 sits at sector 150 (00:02:00) or later. This
//! is what DDP mastering tools write into IMAGE.DAT (the DDPMS main stream
//! says "150 sectors of pregap included") and what a CUE/BIN pair with
//! `INDEX 00 00:00:00` and `INDEX 01 00:02:00` describes, so the same PCM
//! file serves the DDP writer and the CUE writer unchanged.
//!
//! The PCM that goes with a [`Disc`] is 16-bit little-endian interleaved
//! stereo at 44.1 kHz, exactly `total_sectors * 2352` bytes. The lead-out
//! starts at `total_sectors`, which is also the disc length the Red Book
//! limits apply to (it includes the first pregap, as on the pressed disc).
//!
//! All positions in [`CdTrack`] are absolute sectors in that image.

use crate::checks::Check;

/// Stereo sample frames per CD sector (one CD "frame" of 1/75 s).
pub const SAMPLES_PER_SECTOR: usize = 588;
/// Bytes of 16-bit stereo audio per sector.
pub const BYTES_PER_SECTOR: usize = 2352;
/// Sectors per second.
pub const SECTORS_PER_SECOND: u32 = 75;
/// The practical disc length limit we enforce, 79:57.
pub const MAX_SECTORS: u32 = (79 * 60 + 57) * 75;
/// Above this (74:00) some players and plants complain.
pub const LONG_DISC_SECTORS: u32 = 74 * 60 * 75;
/// The 2 second pregap in front of track 1, included at the start of the image.
pub const FIRST_PREGAP: u32 = 150;
/// The shortest track the Red Book allows: 4 seconds.
pub const MIN_TRACK_SECTORS: u32 = 4 * 75;
/// At most 99 tracks on a disc.
pub const MAX_TRACKS: usize = 99;
/// Index numbers go up to 99, so a track holds at most 98 indexes after index 1.
pub const MAX_EXTRA_INDEXES: usize = 98;
/// A CD-Text text longer than this is flagged; most players show far less.
pub const CDTEXT_FIELD_WARN_CHARS: usize = 160;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Disc {
    /// 13 digits (a 12 digit UPC-A is stored with a leading 0), or empty.
    pub upc_ean: String,
    pub title: String,
    pub performer: String,
    pub songwriter: String,
    pub composer: String,
    pub arranger: String,
    pub message: String,
    /// Free text genre for CD-Text.
    pub genre: String,
    pub tracks: Vec<CdTrack>,
    /// Program length: the audio image length in sectors; the lead-out starts here.
    pub total_sectors: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CdTrack {
    pub title: String,
    pub performer: String,
    pub songwriter: String,
    pub composer: String,
    pub arranger: String,
    pub message: String,
    /// 12 characters without dashes, or empty.
    pub isrc: String,
    /// Absolute sector of index 0 (== start when there is no pregap).
    pub pregap_start: u32,
    /// Absolute sector of index 1.
    pub start: u32,
    /// Absolute sectors of index 2, 3, ...
    pub indexes: Vec<u32>,
    pub pre_emphasis: bool,
    pub copy_permitted: bool,
}

impl CdTrack {
    /// The Q channel CONTROL nibble: bit 0 pre-emphasis, bit 1 digital copy permitted.
    pub fn control(&self) -> u8 {
        (self.pre_emphasis as u8) | ((self.copy_permitted as u8) << 1)
    }
}

/// A sector as (minutes, seconds, frames).
pub fn msf(sector: u32) -> (u32, u32, u32) {
    let f = sector % SECTORS_PER_SECOND;
    let s = sector / SECTORS_PER_SECOND;
    (s / 60, s % 60, f)
}

/// "MM:SS:FF" (minutes grow past two digits if they must).
pub fn format_msf(sector: u32) -> String {
    let (m, s, f) = msf(sector);
    format!("{m:02}:{s:02}:{f:02}")
}

/// The sector of "MM:SS:FF" or "MMSSFF"; None for anything else.
pub fn parse_msf(text: &str) -> Option<u32> {
    let t = text.trim();
    let parts: Vec<&str> = if t.contains(':') {
        t.split(':').collect()
    } else if t.len() == 6 {
        vec![&t[0..2], &t[2..4], &t[4..6]]
    } else {
        return None;
    };
    if parts.len() != 3
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let m: u32 = parts[0].parse().ok()?;
    let s: u32 = parts[1].parse().ok()?;
    let f: u32 = parts[2].parse().ok()?;
    if s >= 60 || f >= SECTORS_PER_SECOND {
        return None;
    }
    Some((m * 60 + s) * SECTORS_PER_SECOND + f)
}

/// Sectors needed to hold `samples` stereo sample frames (rounded up).
pub fn sectors_for_samples(samples: u64) -> u32 {
    samples.div_ceil(SAMPLES_PER_SECTOR as u64) as u32
}

/// The first sample frame of a sector.
pub fn sector_to_samples(sector: u32) -> u64 {
    sector as u64 * SAMPLES_PER_SECTOR as u64
}

/// The byte offset of a sector in the PCM image.
pub fn sector_to_byte(sector: u32) -> u64 {
    sector as u64 * BYTES_PER_SECTOR as u64
}

/// Silence to append after `samples` frames so the image ends on a sector boundary.
pub fn padding_to_sector(samples: u64) -> u64 {
    sector_to_samples(sectors_for_samples(samples)) - samples
}

/// The sector after the last one of track `i`: the next track's index 0, or
/// the lead-out for the last track.
pub fn track_end(disc: &Disc, i: usize) -> u32 {
    disc.tracks
        .get(i + 1)
        .map(|t| t.pregap_start)
        .unwrap_or(disc.total_sectors)
}

/// The length of track `i` from index 1 to its end, in sectors (0 if the
/// positions are inconsistent).
pub fn track_length_sectors(disc: &Disc, i: usize) -> u32 {
    track_end(disc, i).saturating_sub(disc.tracks[i].start)
}

/// Strip dashes and spaces and upper case: "us-rc1-76-07839" becomes "USRC17607839".
pub fn normalize_isrc(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '-' | ' ' | '\t'))
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// CCXXXYYNNNNN: 2 letters, 3 letters or digits, 2 digits, 5 digits.
/// Expects the normalized form (see [`normalize_isrc`]).
pub fn valid_isrc(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 12
        && b[0..2].iter().all(|c| c.is_ascii_uppercase())
        && b[2..5]
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && b[5..12].iter().all(|c| c.is_ascii_digit())
}

/// Strip spaces and dashes; a 12 digit UPC-A gets a leading 0 (EAN-13 form).
pub fn normalize_upc(s: &str) -> String {
    let t: String = s
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '\t'))
        .collect();
    if t.len() == 12 && t.bytes().all(|b| b.is_ascii_digit()) {
        format!("0{t}")
    } else {
        t
    }
}

/// 13 digits with a valid EAN-13 check digit.
pub fn valid_ean13(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 13 || !b.iter().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let sum: u32 = b[..12]
        .iter()
        .enumerate()
        .map(|(i, c)| (c - b'0') as u32 * if i % 2 == 0 { 1 } else { 3 })
        .sum();
    (10 - sum % 10) % 10 == (b[12] - b'0') as u32
}

/// The first character of `s` that ISO-8859-1 CD-Text cannot carry: anything
/// above U+00FF, control characters and the C1 range.
pub fn first_non_latin1(s: &str) -> Option<char> {
    s.chars()
        .find(|&c| (c as u32) > 0xFF || (c as u32) < 0x20 || (0x7F..=0x9F).contains(&(c as u32)))
}

fn text_fields(disc: &Disc) -> Vec<(String, &str)> {
    let mut out = vec![
        ("disc title".to_string(), disc.title.as_str()),
        ("disc performer".to_string(), disc.performer.as_str()),
        ("disc songwriter".to_string(), disc.songwriter.as_str()),
        ("disc composer".to_string(), disc.composer.as_str()),
        ("disc arranger".to_string(), disc.arranger.as_str()),
        ("disc message".to_string(), disc.message.as_str()),
        ("genre".to_string(), disc.genre.as_str()),
    ];
    for (i, t) in disc.tracks.iter().enumerate() {
        let n = i + 1;
        out.push((format!("track {n} title"), t.title.as_str()));
        out.push((format!("track {n} performer"), t.performer.as_str()));
        out.push((format!("track {n} songwriter"), t.songwriter.as_str()));
        out.push((format!("track {n} composer"), t.composer.as_str()));
        out.push((format!("track {n} arranger"), t.arranger.as_str()));
        out.push((format!("track {n} message"), t.message.as_str()));
    }
    out
}

/// The Red Book rules (and the practical ones plants apply) for a disc.
/// Every rule gives one Pass check when it holds, or one Fail/Warn/Info
/// check per problem.
pub fn red_book_checks(disc: &Disc) -> Vec<Check> {
    let mut out = Vec::new();
    let n = disc.tracks.len();

    // Track count.
    if n == 0 {
        out.push(Check::fail("cd.track_count", "The disc has no tracks."));
        return out;
    } else if n > MAX_TRACKS {
        out.push(Check::fail(
            "cd.track_count",
            format!("The disc has {n} tracks; a CD holds at most {MAX_TRACKS}."),
        ));
    } else {
        out.push(Check::pass("cd.track_count", format!("{n} tracks.")));
    }

    // Positions: sorted and inside the image.
    let mut pos_ok = true;
    let first = &disc.tracks[0];
    if first.pregap_start != 0 {
        pos_ok = false;
        out.push(Check::fail(
            "cd.first_index0",
            format!(
                "Track 1 index 0 is at {}; it must be at 00:00:00, the start of the image.",
                format_msf(first.pregap_start)
            ),
        ));
    }
    let mut prev_last: Option<u32> = None;
    for (i, t) in disc.tracks.iter().enumerate() {
        let tn = i + 1;
        if t.pregap_start > t.start {
            pos_ok = false;
            out.push(Check::fail(
                "cd.positions",
                format!(
                    "Track {tn}: index 0 ({}) comes after index 1 ({}).",
                    format_msf(t.pregap_start),
                    format_msf(t.start)
                ),
            ));
        }
        if let Some(p) = prev_last {
            if t.pregap_start <= p {
                pos_ok = false;
                out.push(Check::fail(
                    "cd.positions",
                    format!(
                        "Track {tn} starts at {}, not after the previous track's last mark ({}).",
                        format_msf(t.pregap_start),
                        format_msf(p)
                    ),
                ));
            }
        }
        if t.start >= disc.total_sectors {
            pos_ok = false;
            out.push(Check::fail(
                "cd.positions",
                format!(
                    "Track {tn} index 1 ({}) is not inside the image ({}).",
                    format_msf(t.start),
                    format_msf(disc.total_sectors)
                ),
            ));
        }
        prev_last = Some(t.indexes.iter().copied().fold(t.start, u32::max));
    }
    if pos_ok {
        out.push(Check::pass(
            "cd.positions",
            "Track positions are in order and inside the image.",
        ));
    }

    // First pregap.
    if first.start < FIRST_PREGAP {
        out.push(Check::fail(
            "cd.first_pregap",
            format!(
                "Track 1 starts at {}; the Red Book needs at least 2 seconds of pregap before it.",
                format_msf(first.start)
            ),
        ));
    } else if first.start > FIRST_PREGAP {
        out.push(Check::info(
            "cd.first_pregap",
            format!(
                "Track 1 has a {} pregap (longer than the usual 2 seconds).",
                format_msf(first.start)
            ),
        ));
    } else {
        out.push(Check::pass(
            "cd.first_pregap",
            "Track 1 has a 2 second pregap.",
        ));
    }

    // Track lengths.
    let mut short = false;
    for i in 0..n {
        let end = track_end(disc, i);
        let len = end.saturating_sub(disc.tracks[i].start);
        if len < MIN_TRACK_SECTORS {
            short = true;
            out.push(Check::fail(
                "cd.track_min_length",
                format!(
                    "Track {} is {} long; the Red Book minimum is 4 seconds.",
                    i + 1,
                    format_msf(len)
                ),
            ));
        }
    }
    if !short {
        out.push(Check::pass(
            "cd.track_min_length",
            "Every track is at least 4 seconds long.",
        ));
    }

    // Disc length.
    let total = disc.total_sectors;
    if total > MAX_SECTORS {
        out.push(Check::fail(
            "cd.total_length",
            format!(
                "The disc is {} long; the limit is {}.",
                format_msf(total),
                format_msf(MAX_SECTORS)
            ),
        ));
    } else if total > LONG_DISC_SECTORS {
        out.push(Check::warn(
            "cd.total_length",
            format!(
                "The disc is {} long; above 74:00 some players and plants have trouble, ask the plant.",
                format_msf(total)
            ),
        ));
    } else {
        out.push(Check::pass(
            "cd.total_length",
            format!("The disc is {} long.", format_msf(total)),
        ));
    }

    // Indexes.
    let mut idx_ok = true;
    for (i, t) in disc.tracks.iter().enumerate() {
        if t.indexes.len() > MAX_EXTRA_INDEXES {
            idx_ok = false;
            out.push(Check::fail(
                "cd.index_count",
                format!(
                    "Track {} has {} indexes; index numbers stop at 99.",
                    i + 1,
                    t.indexes.len() + 1
                ),
            ));
        }
        let end = track_end(disc, i);
        let mut prev = t.start;
        for (k, &x) in t.indexes.iter().enumerate() {
            if x <= prev || x >= end {
                idx_ok = false;
                out.push(Check::fail(
                    "cd.index_order",
                    format!(
                        "Track {} index {} at {} is not after the previous index or not inside the track.",
                        i + 1,
                        k + 2,
                        format_msf(x)
                    ),
                ));
            }
            prev = x;
        }
    }
    if idx_ok {
        out.push(Check::pass("cd.index_order", "Indexes are in order."));
    }

    // ISRC.
    let mut isrc_ok = true;
    let mut seen: Vec<(&str, usize)> = Vec::new();
    let mut with_isrc = 0;
    for (i, t) in disc.tracks.iter().enumerate() {
        if t.isrc.is_empty() {
            continue;
        }
        with_isrc += 1;
        if !valid_isrc(&t.isrc) {
            isrc_ok = false;
            out.push(Check::fail(
                "cd.isrc_syntax",
                format!(
                    "Track {} ISRC \"{}\" is not of the form CCXXXYYNNNNN (2 letters, 3 letters or digits, 7 digits).",
                    i + 1,
                    t.isrc
                ),
            ));
        }
        if let Some(&(_, j)) = seen.iter().find(|(s, _)| *s == t.isrc) {
            isrc_ok = false;
            out.push(Check::fail(
                "cd.isrc_duplicate",
                format!("Tracks {} and {} share the ISRC {}.", j + 1, i + 1, t.isrc),
            ));
        } else {
            seen.push((&t.isrc, i));
        }
    }
    if with_isrc == 0 {
        out.push(Check::info("cd.isrc_missing", "No track has an ISRC."));
    } else if with_isrc < n {
        out.push(Check::warn(
            "cd.isrc_missing",
            format!("{} of {n} tracks have no ISRC.", n - with_isrc),
        ));
    } else if isrc_ok {
        out.push(Check::pass(
            "cd.isrc_syntax",
            "Every track has a valid ISRC.",
        ));
    }

    // UPC/EAN.
    if disc.upc_ean.is_empty() {
        out.push(Check::info("cd.upc", "No UPC/EAN catalogue number."));
    } else if !valid_ean13(&disc.upc_ean) {
        out.push(Check::fail(
            "cd.upc",
            format!(
                "UPC/EAN \"{}\" is not 13 digits with a valid check digit.",
                disc.upc_ean
            ),
        ));
    } else if disc.upc_ean.bytes().all(|b| b == b'0') {
        out.push(Check::warn(
            "cd.upc",
            "The UPC/EAN is all zeros, which players read as no catalogue number.",
        ));
    } else {
        out.push(Check::pass(
            "cd.upc",
            format!("UPC/EAN {} is valid.", disc.upc_ean),
        ));
    }

    // CD-Text.
    let mut text_ok = true;
    let mut any_text = false;
    for (name, value) in text_fields(disc) {
        if value.is_empty() {
            continue;
        }
        any_text = true;
        if let Some(c) = first_non_latin1(value) {
            text_ok = false;
            out.push(Check::fail(
                "cd.cdtext_charset",
                format!(
                    "The {name} contains '{}' (U+{:04X}), which ISO-8859-1 CD-Text cannot carry.",
                    c.escape_default(),
                    c as u32
                ),
            ));
        }
        let chars = value.chars().count();
        if chars > CDTEXT_FIELD_WARN_CHARS {
            text_ok = false;
            out.push(Check::warn(
                "cd.cdtext_field_length",
                format!(
                    "The {name} is {chars} characters; players show far fewer, keep it under {CDTEXT_FIELD_WARN_CHARS}."
                ),
            ));
        }
    }
    if any_text {
        let packs = crate::cdtext::encode(disc).len();
        if packs > crate::cdtext::MAX_PACKS {
            text_ok = false;
            out.push(Check::fail(
                "cd.cdtext_size",
                format!(
                    "The CD-Text needs {packs} packs; one block holds at most {}. Shorten the texts.",
                    crate::cdtext::MAX_PACKS
                ),
            ));
        }
        let track_titles = disc.tracks.iter().any(|t| !t.title.is_empty());
        if track_titles && disc.title.is_empty() {
            out.push(Check::warn(
                "cd.cdtext_disc_title",
                "Tracks have CD-Text titles but the disc has none.",
            ));
        }
        if text_ok {
            out.push(Check::pass(
                "cd.cdtext",
                format!("CD-Text fits ({packs} packs)."),
            ));
        }
    } else {
        out.push(Check::info("cd.cdtext", "No CD-Text."));
    }

    // Flags worth knowing.
    let emph: Vec<String> = disc
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.pre_emphasis)
        .map(|(i, _)| (i + 1).to_string())
        .collect();
    if !emph.is_empty() {
        out.push(Check::info(
            "cd.pre_emphasis",
            format!(
                "Pre-emphasis is flagged on track(s) {}; the audio must really be pre-emphasised.",
                emph.join(", ")
            ),
        ));
    }

    out
}

fn cue_text(s: &str) -> String {
    s.replace('"', "'")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

/// A CUE sheet for one little-endian BIN of the whole image (CDRWIN syntax,
/// read by cdrdao, ImgBurn and others). The BIN starts with track 1's
/// pregap, so track 1 gets `INDEX 00 00:00:00` and `INDEX 01 00:02:00`;
/// all times are relative to the file, which here equals absolute disc time.
/// Composer, arranger, message and genre go in REM lines (the CUE syntax has
/// no commands for them). Double quotes in texts become single quotes.
pub fn write_cue(disc: &Disc, bin_file_name: &str) -> String {
    let mut s = String::new();
    let line = |s: &mut String, indent: &str, key: &str, v: &str| {
        if !v.is_empty() {
            s.push_str(&format!("{indent}{key} \"{}\"\n", cue_text(v)));
        }
    };
    line(&mut s, "", "REM GENRE", &disc.genre);
    line(&mut s, "", "REM COMPOSER", &disc.composer);
    line(&mut s, "", "REM ARRANGER", &disc.arranger);
    line(&mut s, "", "REM MESSAGE", &disc.message);
    if !disc.upc_ean.is_empty() {
        s.push_str(&format!("CATALOG {}\n", disc.upc_ean));
    }
    line(&mut s, "", "PERFORMER", &disc.performer);
    line(&mut s, "", "SONGWRITER", &disc.songwriter);
    line(&mut s, "", "TITLE", &disc.title);
    s.push_str(&format!("FILE \"{}\" BINARY\n", cue_text(bin_file_name)));
    for (i, t) in disc.tracks.iter().enumerate() {
        s.push_str(&format!("  TRACK {:02} AUDIO\n", i + 1));
        line(&mut s, "    ", "TITLE", &t.title);
        line(&mut s, "    ", "PERFORMER", &t.performer);
        line(&mut s, "    ", "SONGWRITER", &t.songwriter);
        line(&mut s, "    ", "REM COMPOSER", &t.composer);
        line(&mut s, "    ", "REM ARRANGER", &t.arranger);
        line(&mut s, "    ", "REM MESSAGE", &t.message);
        let mut flags = Vec::new();
        if t.copy_permitted {
            flags.push("DCP");
        }
        if t.pre_emphasis {
            flags.push("PRE");
        }
        if !flags.is_empty() {
            s.push_str(&format!("    FLAGS {}\n", flags.join(" ")));
        }
        if !t.isrc.is_empty() {
            s.push_str(&format!("    ISRC {}\n", t.isrc));
        }
        if t.pregap_start < t.start {
            s.push_str(&format!("    INDEX 00 {}\n", format_msf(t.pregap_start)));
        }
        s.push_str(&format!("    INDEX 01 {}\n", format_msf(t.start)));
        for (k, &x) in t.indexes.iter().enumerate() {
            s.push_str(&format!("    INDEX {:02} {}\n", k + 2, format_msf(x)));
        }
    }
    s
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::checks::{worst, Level};

    /// A disc of `lens` tracks (index 1 to end, in seconds) with 2 s gaps
    /// between tracks.
    pub(crate) fn disc_with(lens: &[u32]) -> Disc {
        let mut d = Disc::default();
        let mut pos = 0;
        for (i, &l) in lens.iter().enumerate() {
            let pregap = if i == 0 { FIRST_PREGAP } else { 0 };
            d.tracks.push(CdTrack {
                pregap_start: pos,
                start: pos + pregap,
                ..Default::default()
            });
            pos += pregap + l * 75;
        }
        d.total_sectors = pos;
        d
    }

    fn has(c: &[Check], code: &str, level: Level) -> bool {
        c.iter().any(|x| x.code == code && x.level == level)
    }

    #[test]
    fn sector_maths() {
        assert_eq!(msf(0), (0, 0, 0));
        assert_eq!(msf(150), (0, 2, 0));
        assert_eq!(msf(75 * 61 + 74), (1, 1, 74));
        assert_eq!(format_msf(MAX_SECTORS), "79:57:00");
        assert_eq!(format_msf(100 * 60 * 75), "100:00:00");
        assert_eq!(parse_msf("01:01:74"), Some(75 * 61 + 74));
        assert_eq!(parse_msf("010174"), Some(75 * 61 + 74));
        assert_eq!(parse_msf("00:60:00"), None);
        assert_eq!(parse_msf("00:00:75"), None);
        assert_eq!(parse_msf("x"), None);
        assert_eq!(sectors_for_samples(0), 0);
        assert_eq!(sectors_for_samples(1), 1);
        assert_eq!(sectors_for_samples(588), 1);
        assert_eq!(sectors_for_samples(589), 2);
        assert_eq!(sectors_for_samples(44100), 75);
        assert_eq!(padding_to_sector(589), 587);
        assert_eq!(padding_to_sector(1176), 0);
        assert_eq!(sector_to_byte(150), 150 * 2352);
        assert_eq!(SAMPLES_PER_SECTOR * 4, BYTES_PER_SECTOR);
        assert_eq!(sector_to_samples(75), 44100);
    }

    #[test]
    fn pregap_layout() {
        let d = disc_with(&[10, 20]);
        assert_eq!(d.tracks[0].pregap_start, 0);
        assert_eq!(d.tracks[0].start, FIRST_PREGAP);
        assert_eq!(track_end(&d, 0), 150 + 750);
        assert_eq!(track_length_sectors(&d, 0), 750);
        assert_eq!(track_end(&d, 1), d.total_sectors);
        assert_eq!(track_length_sectors(&d, 1), 1500);
        assert_eq!(worst(&red_book_checks(&d)), Level::Info);
    }

    #[test]
    fn good_disc_passes() {
        let mut d = disc_with(&[180, 200, 240]);
        d.upc_ean = normalize_upc("036000291452");
        d.title = "Album".into();
        d.performer = "Artist".into();
        for (i, t) in d.tracks.iter_mut().enumerate() {
            t.isrc = normalize_isrc(&format!("us-rc1-76-0783{i}"));
            t.title = format!("Song {i} \u{e5}\u{e4}\u{f6}");
        }
        d.tracks[1].pregap_start -= 75;
        d.tracks[2].indexes = vec![d.tracks[2].start + 750];
        let c = red_book_checks(&d);
        assert_eq!(worst(&c), Level::Pass, "{c:#?}");
    }

    #[test]
    fn short_track_fails() {
        let d = disc_with(&[3, 60]);
        let c = red_book_checks(&d);
        assert!(has(&c, "cd.track_min_length", Level::Fail));
        // Exactly 4 s passes.
        let d = disc_with(&[4, 60]);
        assert!(has(
            &red_book_checks(&d),
            "cd.track_min_length",
            Level::Pass
        ));
    }

    #[test]
    fn hundred_tracks_fail() {
        let d = disc_with(&[5; 100]);
        assert!(has(&red_book_checks(&d), "cd.track_count", Level::Fail));
        let d = disc_with(&[5; 99]);
        assert!(has(&red_book_checks(&d), "cd.track_count", Level::Pass));
        assert!(has(
            &red_book_checks(&Disc::default()),
            "cd.track_count",
            Level::Fail
        ));
    }

    #[test]
    fn disc_length_limits() {
        let d = disc_with(&[80 * 60]);
        assert!(has(&red_book_checks(&d), "cd.total_length", Level::Fail));
        let d = disc_with(&[75 * 60]);
        assert!(has(&red_book_checks(&d), "cd.total_length", Level::Warn));
        let d = disc_with(&[70 * 60]);
        assert!(has(&red_book_checks(&d), "cd.total_length", Level::Pass));
    }

    #[test]
    fn first_pregap_and_positions() {
        let mut d = disc_with(&[60, 60]);
        d.tracks[0].start = 100;
        assert!(has(&red_book_checks(&d), "cd.first_pregap", Level::Fail));
        let mut d = disc_with(&[60, 60]);
        d.tracks[0].pregap_start = 10;
        assert!(has(&red_book_checks(&d), "cd.first_index0", Level::Fail));
        let mut d = disc_with(&[60, 60]);
        d.tracks[1].pregap_start = 100;
        assert!(has(&red_book_checks(&d), "cd.positions", Level::Fail));
        let mut d = disc_with(&[60, 60]);
        d.tracks[1].start = d.total_sectors;
        assert!(has(&red_book_checks(&d), "cd.positions", Level::Fail));
    }

    #[test]
    fn indexes() {
        let mut d = disc_with(&[60, 60]);
        let s = d.tracks[0].start;
        d.tracks[0].indexes = vec![s + 100, s + 50];
        assert!(has(&red_book_checks(&d), "cd.index_order", Level::Fail));
        let mut d = disc_with(&[200]);
        let s = d.tracks[0].start;
        d.tracks[0].indexes = (1..=99).map(|k| s + k * 10).collect();
        assert!(has(&red_book_checks(&d), "cd.index_count", Level::Fail));
        d.tracks[0].indexes.pop();
        assert!(!has(&red_book_checks(&d), "cd.index_count", Level::Fail));
    }

    #[test]
    fn isrc_rules() {
        assert!(valid_isrc("USRC17607839"));
        assert!(valid_isrc("GBA1B0601498"));
        assert_eq!(normalize_isrc("us-rc1-76-07839"), "USRC17607839");
        assert!(!valid_isrc("USRC1760783"));
        assert!(!valid_isrc("1SRC17607839"));
        assert!(!valid_isrc("USRC1A607839"));
        assert!(!valid_isrc("USR-17607839"));
        let mut d = disc_with(&[60, 60]);
        d.tracks[0].isrc = "USRC1760783X".into();
        d.tracks[1].isrc = "USRC17607839".into();
        assert!(has(&red_book_checks(&d), "cd.isrc_syntax", Level::Fail));
        d.tracks[0].isrc = "USRC17607839".into();
        assert!(has(&red_book_checks(&d), "cd.isrc_duplicate", Level::Fail));
        d.tracks[0].isrc.clear();
        assert!(has(&red_book_checks(&d), "cd.isrc_missing", Level::Warn));
    }

    #[test]
    fn ean_rules() {
        assert!(valid_ean13("4006381333931"));
        assert!(!valid_ean13("4006381333932"));
        assert!(!valid_ean13("400638133393"));
        assert_eq!(normalize_upc("0 36000 29145 2"), "0036000291452");
        assert!(valid_ean13(&normalize_upc("036000291452")));
        let mut d = disc_with(&[60]);
        d.upc_ean = "4006381333932".into();
        assert!(has(&red_book_checks(&d), "cd.upc", Level::Fail));
        d.upc_ean = "4006381333931".into();
        assert!(has(&red_book_checks(&d), "cd.upc", Level::Pass));
    }

    #[test]
    fn latin1_rules() {
        let mut d = disc_with(&[60]);
        d.title = "Caf\u{e9} \u{c5}ngstr\u{f6}m".into();
        assert!(has(&red_book_checks(&d), "cd.cdtext", Level::Pass));
        d.tracks[0].title = "Snowman \u{2603}".into();
        let c = red_book_checks(&d);
        assert!(has(&c, "cd.cdtext_charset", Level::Fail));
        assert!(c.iter().any(|x| x.message.contains("track 1 title")));
        d.tracks[0].title = "Long dash \u{2014}".into();
        assert!(has(&red_book_checks(&d), "cd.cdtext_charset", Level::Fail));
        d.tracks[0].title = "tab\there".into();
        assert!(has(&red_book_checks(&d), "cd.cdtext_charset", Level::Fail));
        d.tracks[0].title = "x".repeat(200);
        assert!(has(
            &red_book_checks(&d),
            "cd.cdtext_field_length",
            Level::Warn
        ));
        d.tracks[0].title = "x".repeat(4000);
        assert!(has(&red_book_checks(&d), "cd.cdtext_size", Level::Fail));
    }

    #[test]
    fn cue_golden() {
        let mut d = disc_with(&[10, 20]);
        d.upc_ean = "4006381333931".into();
        d.title = "Album \"One\"".into();
        d.performer = "Band".into();
        d.genre = "Rock".into();
        d.composer = "Comp".into();
        d.tracks[0].title = "First".into();
        d.tracks[0].isrc = "USRC17607839".into();
        d.tracks[0].copy_permitted = true;
        d.tracks[0].indexes = vec![150 + 375];
        d.tracks[1].title = "Second".into();
        d.tracks[1].performer = "Guest".into();
        d.tracks[1].pre_emphasis = true;
        d.tracks[1].pregap_start = 900 - 75;
        d.tracks[1].start = 900;
        let want = "\
REM GENRE \"Rock\"
REM COMPOSER \"Comp\"
CATALOG 4006381333931
PERFORMER \"Band\"
TITLE \"Album 'One'\"
FILE \"disc.bin\" BINARY
  TRACK 01 AUDIO
    TITLE \"First\"
    FLAGS DCP
    ISRC USRC17607839
    INDEX 00 00:00:00
    INDEX 01 00:02:00
    INDEX 02 00:07:00
  TRACK 02 AUDIO
    TITLE \"Second\"
    PERFORMER \"Guest\"
    FLAGS PRE
    INDEX 00 00:11:00
    INDEX 01 00:12:00
";
        assert_eq!(write_cue(&d, "disc.bin"), want);
    }
}

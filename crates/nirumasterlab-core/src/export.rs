//! What the exports share: the tags of a track for every format, the
//! markers of the album file, and the "Apple Digital Masters"-style
//! check (an approximation).
//!
//! # Tag keys
//!
//! One set of values ([`Tags`]) goes into every format, under the keys
//! the common taggers use (MusicBrainz Picard's tag mapping first, then
//! Mp3tag and TagLib where Picard has none):
//!
//! | Value | Vorbis (FLAC, Opus) | ID3v2.3 (MP3) | MP4 (M4A) |
//! | --- | --- | --- | --- |
//! | Title, artist, album | TITLE, ARTIST, ALBUM | TIT2, TPE1, TALB | ©nam, ©ART, ©alb |
//! | Album artist | ALBUMARTIST | TPE2 | aART |
//! | Genre | GENRE | TCON | ©gen |
//! | Release date (else year) | DATE | TYER (+ TDAT DDMM) | ©day |
//! | Track number and total | TRACKNUMBER, TRACKTOTAL | TRCK n/N | trkn (and disk 1/1) |
//! | Composer | COMPOSER | TCOM | ©wrt |
//! | Lyricist | LYRICIST | TEXT | ----:LYRICIST |
//! | Publisher (track, else album) | PUBLISHER | TPUB | ----:PUBLISHER |
//! | Label | LABEL | TXXX:LABEL | ----:LABEL |
//! | Catalogue number | CATALOGNUMBER | TXXX:CATALOGNUMBER | ----:CATALOGNUMBER |
//! | UPC/EAN | BARCODE | TXXX:BARCODE | ----:BARCODE |
//! | ISRC | ISRC | TSRC | ----:ISRC |
//! | ISWC | ISWC | TXXX:ISWC | ----:ISWC |
//! | (C) line | COPYRIGHT | TCOP | cprt |
//! | (P) line | PRODUCEDNOTICE | TXXX:PRODUCEDNOTICE | ----:PRODUCEDNOTICE |
//! | Explicit | ITUNESADVISORY=1 | TXXX:ITUNESADVISORY=1 | rtng 1 |
//! | Comment | COMMENT | COMM | ©cmt |
//! | Cover (track, else album) | PICTURE block / METADATA_BLOCK_PICTURE | APIC | covr |
//!
//! (`----:X` is the freeform atom `----:com.apple.iTunes:X`.)
//!
//! Choices: Picard maps its "record label" to TPUB in ID3; the ID3
//! specification calls TPUB "publisher", and the project keeps label and
//! publisher apart, so TPUB is the publisher and the label goes into
//! TXXX:LABEL (Picard's key in the other formats). There is no common
//! key for the (P) line: ID3v2.4 has TPRO, which TagLib calls
//! PRODUCEDNOTICE, so that name is used everywhere (ID3v2.3 has no TPRO,
//! hence the TXXX). Like TCOP and TPRO, the (C) and (P) lines are written
//! without the symbol ("2026 Label"). ITUNESADVISORY is Picard's key for
//! the iTunes advisory (1 explicit). ISWC has no Picard mapping; the
//! plain name is used, as Mp3tag does for unknown fields.
//!
//! WAV (BWF) keeps the standard RIFF INFO set (INAM, IART, IPRD, IGNR,
//! ICRD with the release date, ICMT, ITRK, ICOP, ISRC) and the ISRC in
//! `axml`. There are no standard INFO ids for the composer, label or
//! catalogue number (ICMS is "commissioned by", IENG the engineer), and
//! iXML is not written: it is the production sound format of location
//! recorders (PROJECT, SCENE, TAKE, TAPE) with no fields for release
//! metadata, so it would carry empty or misused fields.
use crate::checks::Check;
use crate::codec::{self, Codec, Id3};
use crate::mp4tag::{Item, Value};
use crate::project::Project;
use std::path::PathBuf;

/// The tags of one track, for every format.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    /// The release date (YYYY-MM-DD) or the year.
    pub date: String,
    pub track: u32,
    pub track_total: u32,
    pub composer: String,
    pub lyricist: String,
    pub publisher: String,
    pub label: String,
    pub catalog: String,
    /// A valid EAN-13 (a UPC-A gets its leading 0), else empty.
    pub barcode: String,
    /// A valid ISRC in its 12 character form, else empty.
    pub isrc: String,
    pub iswc: String,
    pub copyright: String,
    pub p_line: String,
    pub comment: String,
    pub explicit: bool,
    /// The track's cover, else the album's.
    pub cover: Option<PathBuf>,
}

/// `a`, or `b` when `a` is empty (as 0.12 chose the track artist).
fn or<'a>(a: &'a str, b: &'a str) -> &'a str {
    if a.is_empty() {
        b
    } else {
        a
    }
}

impl Tags {
    /// Track `i` of the album (numbered as in the album).
    pub fn for_track(p: &Project, i: usize) -> Tags {
        let t = &p.tracks[i];
        let a = &p.album;
        let isrc = crate::cd::normalize_isrc(&t.isrc);
        let upc = crate::cd::normalize_upc(&a.upc);
        let cover = or(t.cover.trim(), &a.cover);
        Tags {
            title: t.name(),
            artist: or(&t.artist, &a.artist).to_string(),
            album: a.title.clone(),
            album_artist: a.artist.clone(),
            genre: a.genre.clone(),
            date: if a.release_date.trim().is_empty() {
                a.year.clone()
            } else {
                a.release_date.trim().to_string()
            },
            track: i as u32 + 1,
            track_total: p.tracks.len() as u32,
            composer: t.composer.clone(),
            lyricist: t.lyricist.clone(),
            publisher: or(t.publisher.trim(), &a.publisher).to_string(),
            label: a.label.clone(),
            catalog: a.catalog.clone(),
            barcode: if crate::cd::valid_ean13(&upc) {
                upc
            } else {
                String::new()
            },
            isrc: if crate::cd::valid_isrc(&isrc) {
                isrc
            } else {
                String::new()
            },
            iswc: t.iswc.clone(),
            copyright: a.copyright.clone(),
            p_line: a.p_line.clone(),
            comment: a.comment.clone(),
            explicit: t.explicit,
            cover: if cover.trim().is_empty() {
                None
            } else {
                Some(p.resolve(cover))
            },
        }
    }

    /// The year (the first four characters of the date when they are
    /// digits).
    pub fn year(&self) -> String {
        let y: String = self.date.trim().chars().take(4).collect();
        if y.len() == 4 && y.chars().all(|c| c.is_ascii_digit()) {
            y
        } else {
            String::new()
        }
    }

    /// Vorbis comments (FLAC and Opus), empty values left out. The first
    /// twelve keys are in the order 0.12 wrote them.
    pub fn vorbis(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = [
            ("TITLE", self.title.as_str()),
            ("ARTIST", &self.artist),
            ("ALBUM", &self.album),
            ("ALBUMARTIST", &self.album_artist),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        v.push(("TRACKNUMBER".into(), self.track.to_string()));
        v.push(("TRACKTOTAL".into(), self.track_total.to_string()));
        // As 0.12 wrote them (untrimmed).
        for (k, x) in [
            ("DATE", &self.date),
            ("GENRE", &self.genre),
            ("COPYRIGHT", &self.copyright),
            ("COMMENT", &self.comment),
            ("ISRC", &self.isrc),
            ("BARCODE", &self.barcode),
        ] {
            v.push((k.to_string(), x.to_string()));
        }
        for (k, x) in [
            ("COMPOSER", &self.composer),
            ("LYRICIST", &self.lyricist),
            ("PUBLISHER", &self.publisher),
            ("LABEL", &self.label),
            ("CATALOGNUMBER", &self.catalog),
            ("ISWC", &self.iswc),
            ("PRODUCEDNOTICE", &self.p_line),
        ] {
            v.push((k.to_string(), x.trim().to_string()));
        }
        if self.explicit {
            v.push(("ITUNESADVISORY".into(), "1".into()));
        }
        v.retain(|(_, x)| !x.is_empty());
        v
    }

    /// Vorbis comments for Opus: the same plus the cover as a base64
    /// FLAC picture block.
    pub fn opus(&self) -> Result<Vec<(String, String)>, String> {
        let mut v = self.vorbis();
        // A picture whose header cannot be read is left out, as in FLAC.
        if let Some(pic) = self
            .cover
            .as_ref()
            .and_then(|c| crate::flac::Picture::from_file(c).ok())
        {
            let block = crate::flac::picture_block_bytes(&pic)?;
            v.push((
                "METADATA_BLOCK_PICTURE".into(),
                crate::opustag::base64(&block),
            ));
        }
        Ok(v)
    }

    /// The ID3 tags for the MP3.
    pub fn id3(&self) -> Id3 {
        Id3 {
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            album_artist: self.album_artist.clone(),
            year: self.date.clone(),
            track: self.track,
            track_total: self.track_total,
            genre: self.genre.clone(),
            comment: self.comment.clone(),
            isrc: self.isrc.clone(),
            cover: self.cover.clone(),
            composer: self.composer.clone(),
            lyricist: self.lyricist.clone(),
            publisher: self.publisher.clone(),
            copyright: self.copyright.clone(),
            p_line: self.p_line.clone(),
            label: self.label.clone(),
            catalog: self.catalog.clone(),
            barcode: self.barcode.clone(),
            iswc: self.iswc.clone(),
            explicit: self.explicit,
        }
    }

    /// The MP4 items (the cover read from its file).
    pub fn mp4(&self, encoder: &str) -> Result<Vec<Item>, String> {
        let mut v = Vec::new();
        let mut text = |k: &str, x: &str| {
            if !x.trim().is_empty() {
                v.push(Item::text(k, x.trim()));
            }
        };
        text("©nam", &self.title);
        text("©ART", &self.artist);
        text("aART", &self.album_artist);
        text("©alb", &self.album);
        text("©gen", &self.genre);
        text("©day", &self.date);
        text("©wrt", &self.composer);
        text("cprt", &self.copyright);
        text("©cmt", &self.comment);
        text("©too", encoder);
        if self.track > 0 {
            v.push(Item {
                key: "trkn".into(),
                value: Value::Pair(
                    self.track.min(u16::MAX as u32) as u16,
                    self.track_total.min(u16::MAX as u32) as u16,
                ),
            });
            v.push(Item {
                key: "disk".into(),
                value: Value::Pair(1, 1),
            });
        }
        if self.explicit {
            v.push(Item {
                key: "rtng".into(),
                value: Value::Byte(1),
            });
        }
        for (k, x) in [
            ("ISRC", &self.isrc),
            ("LYRICIST", &self.lyricist),
            ("PUBLISHER", &self.publisher),
            ("LABEL", &self.label),
            ("CATALOGNUMBER", &self.catalog),
            ("BARCODE", &self.barcode),
            ("ISWC", &self.iswc),
            ("PRODUCEDNOTICE", &self.p_line),
        ] {
            if !x.trim().is_empty() {
                v.push(Item::itunes(k, x.trim()));
            }
        }
        if let Some(c) = &self.cover {
            let img = std::fs::read(c).map_err(|e| format!("cannot read the cover: {e}"))?;
            v.push(Item {
                key: "covr".into(),
                value: Value::Image(img),
            });
        }
        Ok(v)
    }
}

// ---------------------------------------------------------------- album file

/// A track of the album file: where its gap starts, its index 1 and its
/// index marks (sample frames from the start of the file).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlbumTrack {
    pub title: String,
    pub performer: String,
    pub isrc: String,
    pub pregap: u64,
    pub start: u64,
    pub indexes: Vec<u64>,
}

/// mm:ss:ff (75 frames a second) for a sample position.
fn msf(frame: u64, rate: u32) -> String {
    let f = (frame as f64 * 75.0 / rate as f64).round() as u64;
    format!("{:02}:{:02}:{:02}", f / 75 / 60, f / 75 % 60, f % 75)
}

fn cue_text(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '"' => '\'',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

/// A CUE sheet for the album file (`FILE "<name>" WAVE`). Times are in
/// CD frames (1/75 s), rounded at rates other than 44.1 kHz; the text is
/// UTF-8.
pub fn album_cue(p: &Project, file: &str, rate: u32, tracks: &[AlbumTrack]) -> String {
    let a = &p.album;
    let mut s = String::new();
    let line = |s: &mut String, key: &str, v: &str| {
        if !v.trim().is_empty() {
            s.push_str(&format!("{key} \"{}\"\n", cue_text(v.trim())));
        }
    };
    line(&mut s, "REM GENRE", &a.genre);
    let date = or(a.release_date.trim(), a.year.trim()).to_string();
    if !date.is_empty() {
        s.push_str(&format!("REM DATE {}\n", cue_text(&date)));
    }
    line(&mut s, "REM COMMENT", "NIRUMASTERLAB");
    let upc = crate::cd::normalize_upc(&a.upc);
    if crate::cd::valid_ean13(&upc) {
        s.push_str(&format!("CATALOG {upc}\n"));
    }
    line(&mut s, "PERFORMER", &a.artist);
    line(&mut s, "TITLE", &a.title);
    s.push_str(&format!("FILE \"{}\" WAVE\n", cue_text(file)));
    for (k, t) in tracks.iter().enumerate() {
        s.push_str(&format!("  TRACK {:02} AUDIO\n", k + 1));
        if !t.title.is_empty() {
            s.push_str(&format!("    TITLE \"{}\"\n", cue_text(&t.title)));
        }
        if !t.performer.is_empty() {
            s.push_str(&format!("    PERFORMER \"{}\"\n", cue_text(&t.performer)));
        }
        if !t.isrc.is_empty() {
            s.push_str(&format!("    ISRC {}\n", t.isrc));
        }
        if t.pregap < t.start && msf(t.pregap, rate) != msf(t.start, rate) {
            s.push_str(&format!("    INDEX 00 {}\n", msf(t.pregap, rate)));
        }
        s.push_str(&format!("    INDEX 01 {}\n", msf(t.start, rate)));
        for (j, x) in t.indexes.iter().enumerate() {
            s.push_str(&format!("    INDEX {:02} {}\n", j + 2, msf(*x, rate)));
        }
    }
    s
}

/// The WAV markers: one at each track's index 1 (labelled with the
/// title) and one at each index mark.
pub fn album_cues(tracks: &[AlbumTrack]) -> Vec<crate::wav::CuePoint> {
    let mut v = Vec::new();
    for (k, t) in tracks.iter().enumerate() {
        v.push(crate::wav::CuePoint {
            id: v.len() as u32 + 1,
            frame: t.start,
            label: format!("{:02} {}", k + 1, t.title),
        });
        for (j, x) in t.indexes.iter().enumerate() {
            v.push(crate::wav::CuePoint {
                id: v.len() as u32 + 1,
                frame: *x,
                label: format!("{:02} {} (index {})", k + 1, t.title, j + 2),
            });
        }
    }
    v
}

/// The FLAC CUESHEET of the album file: a track starts at its gap
/// (index 0) when it has one, else at index 1.
pub fn album_cuesheet(p: &Project, tracks: &[AlbumTrack], total: u64) -> crate::flac::CueSheet {
    let upc = crate::cd::normalize_upc(&p.album.upc);
    let mut sheet = crate::flac::CueSheet {
        catalog: if crate::cd::valid_ean13(&upc) {
            upc
        } else {
            String::new()
        },
        tracks: Vec::new(),
        lead_out: total,
    };
    for (k, t) in tracks.iter().enumerate() {
        let off = t.pregap.min(t.start);
        let mut idx = Vec::new();
        if off < t.start {
            idx.push((0u8, 0u64));
        }
        idx.push((1, t.start - off));
        for (j, x) in t.indexes.iter().enumerate() {
            if *x > t.start && j + 2 < 100 {
                idx.push((j as u8 + 2, x - off));
            }
        }
        sheet.tracks.push(crate::flac::CueTrack {
            number: (k + 1).min(99) as u8,
            offset: off,
            isrc: t.isrc.clone(),
            indexes: idx,
        });
    }
    sheet
}

// ---------------------------------------------------------------- ADM check

/// What the "Apple Digital Masters"-style check measured on one master.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AdmMeasure {
    /// The rate the master was encoded at (44.1 kHz: what Apple Music
    /// streams).
    pub rate: u32,
    /// The decoded AAC's true peak (dBTP, 4x).
    pub true_peak: f32,
    /// Decoded samples at or beyond full scale (they clip when the
    /// decoder output is fixed point), both channels.
    pub clipped: usize,
    /// Sample intervals whose true peak is over 0 dBTP (inter-sample
    /// overs).
    pub overs: usize,
    /// The codec's error (the decoded signal minus the time-aligned
    /// master) against the master, over the whole track and in the worst
    /// 400 ms window with music in it (dB; lower is cleaner).
    pub noise_db: f32,
    pub worst_noise_db: f32,
}

/// Encode a master to AAC 256 kbit/s with ffmpeg (the "fast" coder),
/// decode it, and measure (see [`AdmMeasure`]). The master is converted
/// to 44.1 kHz first (our SRC), as Apple encodes for streaming.
pub fn adm_measure(l: &[f32], r: &[f32], rate: u32) -> Result<AdmMeasure, String> {
    let to = 44_100;
    let (ml, mr) = if rate != to {
        crate::src::convert_stereo(l, r, rate, to)
    } else {
        (l.to_vec(), r.to_vec())
    };
    let (dl, dr) = codec::roundtrip(&ml, &mr, to, Codec::Aac256)?;
    let true_peak = crate::truepeak::true_peak_db(&dl, &dr);
    let clipped = dl
        .iter()
        .chain(&dr)
        .filter(|v| v.abs() >= 32767.0 / 32768.0)
        .count();
    let overs = crate::truepeak::count_overs(&dl, &dr, 0.0);
    // The error against the master, leaving out 50 ms at each end (the
    // encoder's start-up and the last block).
    let edge = (to as usize / 20).min(ml.len() / 4);
    let n = ml.len();
    let diff = |a: &[f32], b: &[f32], i0: usize, i1: usize| -> (f64, f64) {
        let mut e = 0.0f64;
        let mut s = 0.0f64;
        for i in i0..i1 {
            let d = (b[i] - a[i]) as f64;
            e += d * d;
            s += a[i] as f64 * a[i] as f64;
        }
        (e, s)
    };
    let db = |e: f64, s: f64| -> f32 {
        if s <= 1e-12 {
            -150.0
        } else {
            (10.0 * (e.max(1e-20) / s).log10()) as f32
        }
    };
    let (mut e, mut s) = (0.0, 0.0);
    let mut worst = f32::NEG_INFINITY;
    let win = to as usize * 2 / 5;
    let mut i = edge;
    while i < n.saturating_sub(edge) {
        let j = (i + win).min(n - edge);
        let (el, sl) = diff(&ml, &dl, i, j);
        let (er, sr) = diff(&mr, &dr, i, j);
        e += el + er;
        s += sl + sr;
        // Only windows with music in them (above -50 dBFS RMS).
        let mean = (sl + sr) / (2.0 * (j - i).max(1) as f64);
        if mean > 1e-5 {
            worst = worst.max(db(el + er, sl + sr));
        }
        i = j;
    }
    Ok(AdmMeasure {
        rate: to,
        true_peak,
        clipped,
        overs,
        noise_db: db(e, s),
        worst_noise_db: if worst.is_finite() { worst } else { -150.0 },
    })
}

/// The checks for one track: PASS when the AAC decodes without clipped
/// samples or inter-sample overs, else WARN; the noise as INFO.
pub fn adm_checks(name: &str, m: &AdmMeasure) -> Vec<Check> {
    let mut v = Vec::new();
    if m.clipped == 0 && m.overs == 0 {
        v.push(Check::pass(
            "adm.clip",
            format!(
                "{name}: AAC 256 decodes to {:+.2} dBTP, no clipped samples, no inter-sample overs",
                m.true_peak
            ),
        ));
    } else {
        v.push(Check::warn(
            "adm.clip",
            format!(
                "{name}: AAC 256 decodes to {:+.2} dBTP with {} clipped samples and {} inter-sample overs: lower the ceiling for Apple Digital Masters",
                m.true_peak, m.clipped, m.overs
            ),
        ));
    }
    v.push(Check::info(
        "adm.noise",
        format!(
            "{name}: codec error {:.1} dB below the master (worst 400 ms: {:.1} dB)",
            -m.noise_db, -m.worst_noise_db
        ),
    ));
    v
}

/// What the ADM-style check is, for the report.
pub const ADM_NOTE: &str = "This is an approximation of Apple's Digital Masters checks, not Apple's tools: \
afconvert (Apple's AAC encoder) and afclip are macOS only. Each digital master is converted to 44.1 kHz \
with NIRUMASTERLAB's SRC, encoded to AAC at 256 kbit/s with ffmpeg's AAC encoder (the fast coder), decoded, \
and measured: the true peak (4x, BS.1770), samples at or beyond full scale (what afclip calls clipped samples) \
and intervals over 0 dBTP (inter-sample overs). The codec error is the decoded signal minus the time-aligned \
master against the master. Apple's encoder makes different peaks and noise: a master with about 1 dB of \
headroom here is usually clean there too, but check with Apple's tools or your distributor before submitting.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Track;

    fn project() -> Project {
        let mut p = Project::default();
        p.album.title = "Mörkt ljus".into();
        p.album.artist = "Åsa".into();
        p.album.year = "2026".into();
        p.album.release_date = "2026-12-24".into();
        p.album.upc = "0123456789012".into();
        p.album.label = "Märket".into();
        p.album.publisher = "Förlaget".into();
        p.album.p_line = "2026 Märket".into();
        p.tracks.push(Track {
            file: "a.wav".into(),
            title: "Svart".into(),
            isrc: "SE-ABC-26-00001".into(),
            composer: "Örjan".into(),
            explicit: true,
            ..Default::default()
        });
        p.tracks.push(Track {
            file: "b.wav".into(),
            publisher: "Eget".into(),
            isrc: "bad".into(),
            ..Default::default()
        });
        p
    }

    #[test]
    fn tags_per_format() {
        let p = project();
        let t = Tags::for_track(&p, 0);
        assert_eq!(t.date, "2026-12-24");
        assert_eq!(t.year(), "2026");
        assert_eq!(t.isrc, "SEABC2600001");
        assert_eq!(t.publisher, "Förlaget");
        let v = t.vorbis();
        let get = |k: &str| v.iter().find(|(a, _)| a == k).map(|(_, b)| b.as_str());
        assert_eq!(get("DATE"), Some("2026-12-24"));
        assert_eq!(get("LABEL"), Some("Märket"));
        assert_eq!(get("PRODUCEDNOTICE"), Some("2026 Märket"));
        assert_eq!(get("ITUNESADVISORY"), Some("1"));
        assert_eq!(get("COMPOSER"), Some("Örjan"));
        assert_eq!(&v[0].0, "TITLE");
        let t2 = Tags::for_track(&p, 1);
        assert_eq!(t2.title, "b");
        assert_eq!(t2.isrc, "");
        assert_eq!(t2.publisher, "Eget");
        assert!(!t2.vorbis().iter().any(|(k, _)| k == "ITUNESADVISORY"));
        let m = t.mp4("NIRUMASTERLAB").unwrap();
        assert_eq!(crate::mp4tag::text(&m, "©day"), Some("2026-12-24"));
        assert_eq!(
            crate::mp4tag::text(&m, "----:com.apple.iTunes:LABEL"),
            Some("Märket")
        );
        assert!(m
            .iter()
            .any(|i| i.key == "rtng" && i.value == Value::Byte(1)));
        let id3 = t.id3();
        assert_eq!(id3.year, "2026-12-24");
        assert!(id3.explicit);
    }

    #[test]
    fn album_markers() {
        let p = project();
        let tracks = vec![
            AlbumTrack {
                title: "Svart \"natt\"".into(),
                performer: "Åsa".into(),
                isrc: "SEABC2600001".into(),
                pregap: 0,
                start: 48_000,
                indexes: vec![96_000],
            },
            AlbumTrack {
                title: "Två".into(),
                pregap: 480_000,
                start: 576_000,
                ..Default::default()
            },
        ];
        let cue = album_cue(&p, "Mörkt ljus.wav", 48_000, &tracks);
        for want in [
            "CATALOG 0123456789012",
            "FILE \"Mörkt ljus.wav\" WAVE",
            "TITLE \"Svart 'natt'\"",
            "INDEX 00 00:00:00",
            "INDEX 01 00:01:00",
            "INDEX 02 00:02:00",
            "  TRACK 02 AUDIO",
            "INDEX 00 00:10:00",
            "INDEX 01 00:12:00",
            "REM DATE 2026-12-24",
        ] {
            assert!(cue.contains(want), "{want} in\n{cue}");
        }
        let c = album_cues(&tracks);
        assert_eq!(c.len(), 3);
        assert_eq!((c[1].id, c[1].frame), (2, 96_000));
        let s = album_cuesheet(&p, &tracks, 1_000_000);
        assert_eq!(s.tracks[0].offset, 0);
        assert_eq!(s.tracks[0].indexes, vec![(0, 0), (1, 48_000), (2, 96_000)]);
        assert_eq!(s.tracks[1].offset, 480_000);
        assert_eq!(s.tracks[1].indexes, vec![(0, 0), (1, 96_000)]);
    }

    #[test]
    fn adm_measures_a_clean_and_a_hot_master() {
        if !codec::ffmpeg_has_aac() {
            eprintln!("note: no AAC encoder, skipping the ADM check");
            return;
        }
        let rate = 48_000;
        let n = rate as usize * 2;
        let mut x = 1u32;
        let noise: Vec<f32> = (0..n)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                let t = i as f32 / rate as f32;
                (t * 220.0 * std::f32::consts::TAU).sin() * 0.4
                    + (t * 3300.0 * std::f32::consts::TAU).sin() * 0.2
                    + ((x % 2000) as f32 / 1000.0 - 1.0) * 0.1
            })
            .collect();
        let quiet: Vec<f32> = noise.iter().map(|v| v * 0.3).collect();
        let m = adm_measure(&quiet, &quiet, rate).unwrap();
        assert_eq!(m.rate, 44_100);
        assert_eq!((m.clipped, m.overs), (0, 0), "{m:?}");
        assert!(m.noise_db < -10.0 && m.noise_db > -80.0, "{m:?}");
        assert!(m.worst_noise_db >= m.noise_db - 0.5, "{m:?}");
        assert_eq!(adm_checks("x", &m)[0].level, crate::checks::Level::Pass);
        // A square wave at full scale: the codec rings over.
        let hot: Vec<f32> = (0..n)
            .map(|i| if (i / 40) % 2 == 0 { 0.999 } else { -0.999 })
            .collect();
        let m = adm_measure(&hot, &hot, rate).unwrap();
        assert!(m.overs > 0 && m.true_peak > 0.0, "{m:?}");
        assert_eq!(adm_checks("x", &m)[0].level, crate::checks::Level::Warn);
    }
}

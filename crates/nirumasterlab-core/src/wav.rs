//! WAV and Broadcast Wave (BWF) writing, and reading a WAV file's format
//! and metadata.
//!
//! The writer streams planar samples through a large `BufWriter` into
//! `<name>.part` next to the destination and renames it into place in
//! [`WavWriter::finish`], so a cancelled or failed export never leaves a
//! half file under the real name.
//!
//! Layout of a written file, in this order:
//!
//! * `RIFF` header, then a 28 byte `JUNK` chunk reserved for `ds64`
//!   (EBU Tech 3306). When the file passes 4 GiB, `finish` rewrites the
//!   header as `RF64`, turns `JUNK` into `ds64` with the 64-bit sizes and
//!   sets the 32-bit sizes to 0xFFFFFFFF, exactly as Tech 3306 describes.
//! * `fmt `: plain PCM (format 1) for 16 and 24 bit with one or two
//!   channels, IEEE float (format 3, with `cbSize` 0) for 32-bit float,
//!   and WAVE_FORMAT_EXTENSIBLE only for more than two channels. Format 1
//!   at 24 bit is what nearly every tool writes and reads; some older
//!   programs refuse EXTENSIBLE, none we know of refuse 24-bit format 1.
//! * `fact` for float files (the frame count), as the WAV rules ask for
//!   every non-PCM format.
//! * `bext` (EBU Tech 3285 version 2: the loudness fields are filled when
//!   given and 0x7FFF, "not used", otherwise).
//! * `LIST`/`INFO` with INAM, IART, IPRD, IGNR, ICRD, ICMT, ITRK, ICOP,
//!   ISRC and ISFT "NIRUMASTERLAB". The text is UTF-8 (what REAPER, ffmpeg
//!   and most current tools write; the RIFF specification names no
//!   character set).
//! * `axml` with the ISRC as EBU Tech 3352 recommends, when an ISRC is set.
//! * `data`, padded to an even size.
//!
//! The ISRC is written twice, on purpose. EBU Tech 3352 (2012) is the
//! standard way: an EBUCore `dc:identifier` "ISRC:CCXXXYYNNNNN" in the
//! `axml` chunk; JUCE (and so many plugins and DAWs built on it) reads and
//! writes exactly this form. In practice many taggers and players read the
//! `LIST`/`INFO` entry `ISRC` instead: TagLib maps it to the ISRC property
//! and ffprobe shows it as the tag `ISRC`, even though the original RIFF
//! specification defines `ISRC` as "source". As the value is a valid ISRC
//! in both places, writing both is the most interoperable choice. The
//! reader prefers `axml` and accepts the INFO entry only when it looks
//! like an ISRC, so an old file whose INFO `ISRC` means "source" is not
//! misread.
//!
//! `bext` text fields are defined as ASCII. Common Latin letters with
//! accents are folded to plain ones there (Ljungskile and Åsa stay
//! readable as "Asa"); the full UTF-8 text goes into `LIST`/`INFO`.

use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleFormat {
    Int16,
    Int24,
    Float32,
}

impl SampleFormat {
    pub fn bits(self) -> u16 {
        match self {
            SampleFormat::Int16 => 16,
            SampleFormat::Int24 => 24,
            SampleFormat::Float32 => 32,
        }
    }

    fn bytes(self) -> usize {
        self.bits() as usize / 8
    }
}

/// Metadata for a written WAV. Empty strings and `None` are not written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WavMeta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    /// YYYY or YYYY-MM-DD.
    pub date: String,
    pub comment: String,
    pub track: String,
    /// CC-XXX-YY-NNNNN, with or without the hyphens.
    pub isrc: String,
    pub copyright: String,
    // BWF bext:
    pub description: String,
    pub originator: String,
    pub originator_reference: String,
    /// yyyy-mm-dd.
    pub origination_date: String,
    /// hh:mm:ss.
    pub origination_time: String,
    /// Samples since midnight of the first sample.
    pub time_reference: u64,
    /// EBU R 98 coding history lines. Empty: the writer adds one line
    /// describing the file, see [`coding_history_line`].
    pub coding_history: String,
    // BWF version 2 loudness (EBU Tech 3285 v2, stored as round(100 x)):
    /// Integrated loudness, LUFS.
    pub loudness_lufs: Option<f32>,
    /// Loudness range, LU.
    pub loudness_range: Option<f32>,
    /// Maximum true peak, dBTP.
    pub true_peak_dbtp: Option<f32>,
    /// Highest momentary loudness, LUFS.
    pub max_momentary: Option<f32>,
    /// Highest short-term loudness, LUFS.
    pub max_short_term: Option<f32>,
}

/// One EBU R 98 coding history line for a file this writer makes, for
/// example "A=PCM,F=48000,W=24,M=stereo,T=NIRUMASTERLAB\r\n".
pub fn coding_history_line(rate: u32, channels: u16, format: SampleFormat) -> String {
    let a = if format == SampleFormat::Float32 {
        "PCM_FLOAT"
    } else {
        "PCM"
    };
    let m = match channels {
        1 => "mono".to_string(),
        2 => "stereo".to_string(),
        n => format!("multichannel {n}"),
    };
    format!(
        "A={a},F={rate},W={},M={m},T=NIRUMASTERLAB\r\n",
        format.bits()
    )
}

/// The ISRC in its 12 character form (upper case, no hyphens or spaces),
/// or None when it does not have the ISRC shape: 2 letters (country),
/// 3 letters or digits (registrant), 2 digits (year), 5 digits.
pub fn normalize_isrc(s: &str) -> Option<String> {
    let s = s.trim();
    let s = s
        .strip_prefix("ISRC:")
        .or_else(|| s.strip_prefix("isrc:"))
        .unwrap_or(s);
    let c: String = s
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '_'))
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let b = c.as_bytes();
    let ok = b.len() == 12
        && b[0..2].iter().all(|x| x.is_ascii_uppercase())
        && b[2..5].iter().all(|x| x.is_ascii_alphanumeric())
        && b[5..12].iter().all(|x| x.is_ascii_digit());
    ok.then_some(c)
}

/// Fold text to ASCII for the bext fields.
fn ascii_fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            out.push_str(fold_char(ch).unwrap_or("?"));
        }
    }
    out
}

/// Text in plain ASCII (0.60: safe file names): letters with accents
/// become plain ones ("Čachtice" to "Cachtice"), characters with no
/// plain form are left out.
pub fn ascii_only(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else if let Some(r) = fold_char(ch) {
            out.push_str(r);
        }
    }
    out
}

/// A character outside ASCII as ASCII; None when it has no plain form.
fn fold_char(ch: char) -> Option<&'static str> {
    let r = match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => "a",
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' => "A",
        'æ' => "ae",
        'Æ' => "AE",
        'ç' | 'č' | 'ć' => "c",
        'Ç' | 'Č' | 'Ć' => "C",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => "e",
        'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ę' | 'Ě' => "E",
        'ì' | 'í' | 'î' | 'ï' => "i",
        'Ì' | 'Í' | 'Î' | 'Ï' => "I",
        'ñ' | 'ń' | 'ň' => "n",
        'Ñ' | 'Ń' | 'Ň' => "N",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => "o",
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō' => "O",
        'ù' | 'ú' | 'û' | 'ü' | 'ů' => "u",
        'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ů' => "U",
        'ý' | 'ÿ' => "y",
        'Ý' => "Y",
        'ß' => "ss",
        'š' | 'ś' => "s",
        'Š' | 'Ś' => "S",
        'ž' | 'ź' | 'ż' => "z",
        'Ž' | 'Ź' | 'Ż' => "Z",
        'ł' => "l",
        'Ł' => "L",
        'ř' => "r",
        'Ř' => "R",
        'đ' | 'ð' => "d",
        'Đ' | 'Ð' => "D",
        'þ' => "th",
        'Þ' => "Th",
        '©' => "(c)",
        '℗' => "(p)",
        '\u{2018}' | '\u{2019}' => "'",
        '\u{201c}' | '\u{201d}' => "\"",
        '\u{2013}' | '\u{2014}' => "-",
        'ă' | 'ą' => "a",
        'Ă' | 'Ą' => "A",
        'ď' => "d",
        'Ď' => "D",
        'ğ' | 'ģ' => "g",
        'Ğ' | 'Ģ' => "G",
        'ı' | 'ī' | 'į' => "i",
        'İ' | 'Ī' | 'Į' => "I",
        'ķ' => "k",
        'Ķ' => "K",
        'ľ' | 'ĺ' | 'ļ' => "l",
        'Ľ' | 'Ĺ' | 'Ļ' => "L",
        'ņ' => "n",
        'Ņ' => "N",
        'ő' | 'ŏ' => "o",
        'Ő' | 'Ŏ' => "O",
        'œ' => "oe",
        'Œ' => "OE",
        'ŕ' => "r",
        'Ŕ' => "R",
        'ș' | 'ş' => "s",
        'Ș' | 'Ş' => "S",
        'ť' | 'ț' | 'ţ' => "t",
        'Ť' | 'Ț' | 'Ţ' => "T",
        'ű' | 'ū' | 'ų' => "u",
        'Ű' | 'Ū' | 'Ų' => "U",
        'ŷ' => "y",
        'Ÿ' | 'Ŷ' => "Y",
        '\u{00a0}' => " ",
        _ => return None,
    };
    Some(r)
}

/// A fixed-size ASCII field, NUL padded (and cut when too long).
fn put_fixed(b: &mut Vec<u8>, s: &str, len: usize) {
    let s = ascii_fold(s);
    let bytes = s.as_bytes();
    let n = bytes.len().min(len);
    b.extend_from_slice(&bytes[..n]);
    b.resize(b.len() + len - n, 0);
}

/// The bext body (Tech 3285 v2): 602 fixed bytes and the coding history.
fn bext_body(m: &WavMeta, rate: u32, channels: u16, format: SampleFormat) -> Vec<u8> {
    let mut b = Vec::with_capacity(700);
    put_fixed(&mut b, &m.description, 256);
    put_fixed(&mut b, &m.originator, 32);
    put_fixed(&mut b, &m.originator_reference, 32);
    put_fixed(&mut b, &m.origination_date, 10);
    put_fixed(&mut b, &m.origination_time, 8);
    b.extend_from_slice(&m.time_reference.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&[0u8; 64]); // UMID
    for v in [
        m.loudness_lufs,
        m.loudness_range,
        m.true_peak_dbtp,
        m.max_momentary,
        m.max_short_term,
    ] {
        let w: i16 = match v {
            Some(x) if x.is_finite() => (x as f64 * 100.0).round().clamp(-9999.0, 9999.0) as i16,
            _ => 0x7fff,
        };
        b.extend_from_slice(&w.to_le_bytes());
    }
    b.extend_from_slice(&[0u8; 180]);
    debug_assert_eq!(b.len(), 602);
    let mut hist = ascii_fold(&m.coding_history);
    if hist.is_empty() {
        hist = coding_history_line(rate, channels, format);
    }
    b.extend_from_slice(hist.as_bytes());
    b
}

/// The LIST/INFO body ("INFO" and the subchunks), or None when empty.
fn info_body(m: &WavMeta, isrc: &str) -> Vec<u8> {
    info_body_by(m, isrc, "NIRUMASTERLAB")
}

fn info_body_by(m: &WavMeta, isrc: &str, software: &str) -> Vec<u8> {
    let mut b = b"INFO".to_vec();
    for (id, v) in [
        (b"INAM", m.title.as_str()),
        (b"IART", m.artist.as_str()),
        (b"IPRD", m.album.as_str()),
        (b"IGNR", m.genre.as_str()),
        (b"ICRD", m.date.as_str()),
        (b"ICMT", m.comment.as_str()),
        (b"ITRK", m.track.as_str()),
        (b"ICOP", m.copyright.as_str()),
        (b"ISRC", isrc),
        (b"ISFT", software),
    ] {
        let v = v.trim_matches('\0');
        if v.is_empty() {
            continue;
        }
        b.extend_from_slice(id);
        let len = v.len() + 1; // with the terminating NUL
        b.extend_from_slice(&(len as u32).to_le_bytes());
        b.extend_from_slice(v.as_bytes());
        b.push(0);
        if len % 2 == 1 {
            b.push(0);
        }
    }
    b
}

/// The metadata chunks a file with `meta` carries (bext, LIST/INFO with
/// ISFT `software`, and axml when there is an ISRC), each padded to an
/// even size, for a writer of its own that puts them between `fmt ` and
/// `data` (NIRUDAW's exports). Fails on an invalid ISRC.
pub fn meta_chunks(
    meta: &WavMeta,
    rate: u32,
    channels: u16,
    format: SampleFormat,
    software: &str,
) -> Result<Vec<u8>, String> {
    let isrc = if meta.isrc.trim().is_empty() {
        String::new()
    } else {
        normalize_isrc(&meta.isrc).ok_or_else(|| {
            format!(
                "the ISRC {} must look like CC-XXX-YY-NNNNN (for example SE-ABC-26-00001)",
                meta.isrc.trim()
            )
        })?
    };
    let mut h = Vec::with_capacity(2048);
    chunk(&mut h, b"bext", &bext_body(meta, rate, channels, format));
    chunk(&mut h, b"LIST", &info_body_by(meta, &isrc, software));
    if !isrc.is_empty() {
        chunk(&mut h, b"axml", &axml_body(&isrc));
    }
    Ok(h)
}

/// The axml body carrying the ISRC as EBU Tech 3352 example 1 shows it.
fn axml_body(isrc: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <ebucore:ebuCoreMain xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:ebucore=\"urn:ebu:metadata-schema:ebuCore_2012\">\
         <ebucore:coreMetadata>\
         <ebucore:identifier typeLabel=\"GUID\" typeDefinition=\"Globally Unique Identifier\" \
         formatLabel=\"ISRC\" formatDefinition=\"International Standard Recording Code\" \
         formatLink=\"http://www.ebu.ch/metadata/cs/ebu_IdentifierTypeCodeCS.xml#3.7\">\
         <dc:identifier>ISRC:{isrc}</dc:identifier>\
         </ebucore:identifier>\
         </ebucore:coreMetadata>\
         </ebucore:ebuCoreMain>\n"
    )
    .into_bytes()
}

fn chunk(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

/// Speaker masks for WAVE_FORMAT_EXTENSIBLE (the usual layouts).
fn channel_mask(ch: u16) -> u32 {
    match ch {
        1 => 0x4,
        2 => 0x3,
        3 => 0x7,
        4 => 0x33,
        5 => 0x37,
        6 => 0x3f,
        7 => 0x13f,
        8 => 0x63f,
        _ => 0,
    }
}

fn fmt_body(rate: u32, ch: u16, format: SampleFormat) -> Vec<u8> {
    let bits = format.bits();
    let align = ch * bits / 8;
    let float = format == SampleFormat::Float32;
    let ext = ch > 2;
    let tag: u16 = if ext {
        0xfffe
    } else if float {
        3
    } else {
        1
    };
    let mut b = Vec::with_capacity(40);
    b.extend_from_slice(&tag.to_le_bytes());
    b.extend_from_slice(&ch.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate.saturating_mul(align as u32)).to_le_bytes());
    b.extend_from_slice(&align.to_le_bytes());
    b.extend_from_slice(&bits.to_le_bytes());
    if ext {
        b.extend_from_slice(&22u16.to_le_bytes());
        b.extend_from_slice(&bits.to_le_bytes()); // valid bits
        b.extend_from_slice(&channel_mask(ch).to_le_bytes());
        // KSDATAFORMAT_SUBTYPE_PCM or _IEEE_FLOAT.
        b.extend_from_slice(&(if float { 3u16 } else { 1 }).to_le_bytes());
        b.extend_from_slice(&[
            0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
        ]);
    } else if float {
        b.extend_from_slice(&0u16.to_le_bytes());
    }
    b
}

/// A marker in a WAV file (`cue ` chunk) with its label (`labl`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CuePoint {
    /// A unique number (1, 2, ...).
    pub id: u32,
    /// The sample frame it marks.
    pub frame: u64,
    pub label: String,
}

/// The `cue ` body and the `LIST` body ("adtl" and the `labl` chunks).
fn cue_bodies(cues: &[CuePoint]) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidInput, m.to_string());
    let mut cue = Vec::with_capacity(4 + 24 * cues.len());
    cue.extend_from_slice(&(cues.len() as u32).to_le_bytes());
    let mut adtl = b"adtl".to_vec();
    for c in cues {
        let pos = u32::try_from(c.frame).map_err(|_| bad("a marker past 2^32 frames"))?;
        cue.extend_from_slice(&c.id.to_le_bytes());
        cue.extend_from_slice(&pos.to_le_bytes()); // dwPosition
        cue.extend_from_slice(b"data");
        cue.extend_from_slice(&0u32.to_le_bytes()); // chunk start
        cue.extend_from_slice(&0u32.to_le_bytes()); // block start
        cue.extend_from_slice(&pos.to_le_bytes()); // sample offset
        let text = c.label.trim_matches('\0');
        let mut body = c.id.to_le_bytes().to_vec();
        body.extend_from_slice(text.as_bytes());
        body.push(0);
        chunk(&mut adtl, b"labl", &body);
    }
    Ok((cue, adtl))
}

/// The markers of a WAV file (the `cue ` chunk, labels from `LIST`/`adtl`),
/// in file order.
pub fn read_cues(path: &Path) -> Result<Vec<CuePoint>, String> {
    let mut f = File::open(path).map_err(|e| format!("cannot read the file: {e}"))?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    let mut head = [0u8; 12];
    f.read_exact(&mut head).map_err(|_| "not a WAV file")?;
    if &head[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let mut cues = Vec::new();
    let mut labels: Vec<(u32, String)> = Vec::new();
    let mut p = 12u64;
    while p + 8 <= len {
        f.seek(SeekFrom::Start(p)).map_err(|e| e.to_string())?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h).map_err(|e| e.to_string())?;
        let size = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as u64;
        let id = [h[0], h[1], h[2], h[3]];
        if (&id == b"cue " || &id == b"LIST") && size <= MAX_META_CHUNK {
            let mut body = vec![0u8; size.min(len - p - 8) as usize];
            f.read_exact(&mut body).map_err(|e| e.to_string())?;
            if &id == b"cue " {
                let n = le32(&body, 0).unwrap_or(0) as usize;
                for k in 0..n {
                    let at = 4 + 24 * k;
                    if let (Some(i), Some(off)) = (le32(&body, at), le32(&body, at + 20)) {
                        cues.push(CuePoint {
                            id: i,
                            frame: off as u64,
                            label: String::new(),
                        });
                    }
                }
            } else if body.starts_with(b"adtl") {
                let mut q = 4;
                while q + 8 <= body.len() {
                    let sid = &body[q..q + 4];
                    let n = le32(&body, q + 4).unwrap_or(0) as usize;
                    let b = &body[q + 8..(q + 8 + n).min(body.len())];
                    if sid == b"labl" && b.len() >= 4 {
                        labels.push((le32(b, 0).unwrap_or(0), text(&b[4..])));
                    }
                    q += 8 + n + (n & 1);
                }
            }
        }
        p += 8 + size + (size & 1);
    }
    for c in &mut cues {
        if let Some((_, l)) = labels.iter().find(|(i, _)| *i == c.id) {
            c.label = l.clone();
        }
    }
    Ok(cues)
}

/// Frames per block when interleaving.
const BLOCK: usize = 8192;
/// The largest size a 32-bit RIFF field holds.
const RIFF_LIMIT: u64 = 0xffff_ffff;

/// Streaming writer: the samples given are already dithered and quantised
/// by the caller; Int16 and Int24 convert by round(x * 2^(bits-1)),
/// clamped to the integer range. Non-finite samples are written as 0.
pub struct WavWriter {
    out: Option<BufWriter<File>>,
    part: PathBuf,
    dest: PathBuf,
    channels: u16,
    format: SampleFormat,
    frames: u64,
    data_bytes: u64,
    /// File offsets of the data chunk's size field and of the fact value.
    data_size_at: u64,
    fact_at: Option<u64>,
    /// Bytes before the data body.
    header_len: u64,
    /// RIFF becomes RF64 above this (tests make it small).
    limit: u64,
    buf: Vec<u8>,
    /// Set once the file is in place.
    done: bool,
}

impl WavWriter {
    /// Start a file. Fails on an invalid ISRC (see [`normalize_isrc`]), a
    /// channel count of 0 or a rate of 0.
    pub fn create(
        path: &Path,
        rate: u32,
        channels: u16,
        format: SampleFormat,
        meta: &WavMeta,
    ) -> io::Result<WavWriter> {
        Self::create_ext(path, rate, channels, format, Some(meta), RIFF_LIMIT)
    }

    /// `meta` None writes a plain WAV (no bext, INFO or axml) for temporary
    /// files handed to other tools; `limit` is the RF64 threshold.
    pub(crate) fn create_ext(
        path: &Path,
        rate: u32,
        channels: u16,
        format: SampleFormat,
        meta: Option<&WavMeta>,
        limit: u64,
    ) -> io::Result<WavWriter> {
        Self::create_inner(path, rate, channels, format, meta, &[], limit)
    }

    /// A file with markers: a `cue ` chunk and a `LIST`/`adtl` chunk with
    /// a `labl` (the label text) per point, before the data (the positions
    /// are known up front; readers find the chunks anywhere).
    pub fn create_with_cues(
        path: &Path,
        rate: u32,
        channels: u16,
        format: SampleFormat,
        meta: &WavMeta,
        cues: &[CuePoint],
    ) -> io::Result<WavWriter> {
        Self::create_inner(path, rate, channels, format, Some(meta), cues, RIFF_LIMIT)
    }

    fn create_inner(
        path: &Path,
        rate: u32,
        channels: u16,
        format: SampleFormat,
        meta: Option<&WavMeta>,
        cues: &[CuePoint],
        limit: u64,
    ) -> io::Result<WavWriter> {
        let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidInput, m.to_string());
        if channels == 0 || rate == 0 {
            return Err(bad("a WAV needs a rate and at least one channel"));
        }
        let isrc = match meta {
            Some(m) if !m.isrc.trim().is_empty() => normalize_isrc(&m.isrc).ok_or_else(|| {
                bad("the ISRC must look like CC-XXX-YY-NNNNN (for example SE-ABC-26-00001)")
            })?,
            _ => String::new(),
        };
        let mut h = Vec::with_capacity(4096);
        h.extend_from_slice(b"RIFF\0\0\0\0WAVE");
        chunk(&mut h, b"JUNK", &[0u8; 28]);
        chunk(&mut h, b"fmt ", &fmt_body(rate, channels, format));
        let mut fact_at = None;
        if format == SampleFormat::Float32 {
            fact_at = Some(h.len() as u64 + 8);
            chunk(&mut h, b"fact", &[0u8; 4]);
        }
        if let Some(m) = meta {
            chunk(&mut h, b"bext", &bext_body(m, rate, channels, format));
            chunk(&mut h, b"LIST", &info_body(m, &isrc));
            if !isrc.is_empty() {
                chunk(&mut h, b"axml", &axml_body(&isrc));
            }
        }
        if !cues.is_empty() {
            let (cue, adtl) = cue_bodies(cues)?;
            chunk(&mut h, b"cue ", &cue);
            chunk(&mut h, b"LIST", &adtl);
        }
        h.extend_from_slice(b"data\0\0\0\0");
        let data_size_at = h.len() as u64 - 4;
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let file = File::create(&part)?;
        let mut out = BufWriter::with_capacity(1 << 20, file);
        if let Err(e) = out.write_all(&h) {
            drop(out);
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        Ok(WavWriter {
            out: Some(out),
            part,
            dest: path.to_path_buf(),
            channels,
            format,
            frames: 0,
            data_bytes: 0,
            data_size_at,
            fact_at,
            header_len: h.len() as u64,
            limit,
            buf: Vec::with_capacity(BLOCK * channels as usize * format.bytes()),
            done: false,
        })
    }

    /// Append planar samples: one slice per channel, all the same length.
    pub fn write(&mut self, chans: &[&[f32]]) -> io::Result<()> {
        if chans.len() != self.channels as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "{} channels given, the file has {}",
                    chans.len(),
                    self.channels
                ),
            ));
        }
        let n = chans.first().map(|c| c.len()).unwrap_or(0);
        if chans.iter().any(|c| c.len() != n) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the channels differ in length",
            ));
        }
        let out = self
            .out
            .as_mut()
            .ok_or_else(|| io::Error::other("the WAV writer has failed"))?;
        let mut at = 0;
        while at < n {
            let m = BLOCK.min(n - at);
            self.buf.clear();
            match self.format {
                SampleFormat::Int16 => {
                    for f in at..at + m {
                        for c in chans {
                            let v = (c[f] * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                            self.buf.extend_from_slice(&v.to_le_bytes());
                        }
                    }
                }
                SampleFormat::Int24 => {
                    for f in at..at + m {
                        for c in chans {
                            let v = (c[f] * 8_388_608.0)
                                .round()
                                .clamp(-8_388_608.0, 8_388_607.0)
                                as i32;
                            self.buf.extend_from_slice(&v.to_le_bytes()[..3]);
                        }
                    }
                }
                SampleFormat::Float32 => {
                    for f in at..at + m {
                        for c in chans {
                            let v = if c[f].is_finite() { c[f] } else { 0.0 };
                            self.buf.extend_from_slice(&v.to_le_bytes());
                        }
                    }
                }
            }
            if let Err(e) = out.write_all(&self.buf) {
                self.out = None;
                return Err(e);
            }
            at += m;
        }
        self.frames += n as u64;
        self.data_bytes += (n * self.channels as usize * self.format.bytes()) as u64;
        Ok(())
    }

    /// Write the sizes (RF64 when the file passes 4 GiB), flush, sync and
    /// move the file into place. Gives the number of frames written.
    pub fn finish(mut self) -> io::Result<u64> {
        let mut out = self
            .out
            .take()
            .ok_or_else(|| io::Error::other("the WAV writer has failed"))?;
        let pad = self.data_bytes & 1;
        if pad == 1 {
            out.write_all(&[0])?;
        }
        out.flush()?;
        let mut file = out.into_inner().map_err(|e| e.into_error())?;
        let riff_size = self.header_len + self.data_bytes + pad - 8;
        let rf64 = riff_size > self.limit || self.data_bytes > self.limit;
        let put = |f: &mut File, at: u64, b: &[u8]| -> io::Result<()> {
            f.seek(SeekFrom::Start(at))?;
            f.write_all(b)
        };
        if rf64 {
            put(&mut file, 0, b"RF64")?;
            put(&mut file, 4, &u32::MAX.to_le_bytes())?;
            let mut ds = Vec::with_capacity(36);
            ds.extend_from_slice(b"ds64");
            ds.extend_from_slice(&28u32.to_le_bytes());
            ds.extend_from_slice(&riff_size.to_le_bytes());
            ds.extend_from_slice(&self.data_bytes.to_le_bytes());
            ds.extend_from_slice(&self.frames.to_le_bytes());
            ds.extend_from_slice(&0u32.to_le_bytes());
            put(&mut file, 12, &ds)?;
            put(&mut file, self.data_size_at, &u32::MAX.to_le_bytes())?;
            if let Some(at) = self.fact_at {
                put(&mut file, at, &u32::MAX.to_le_bytes())?;
            }
        } else {
            put(&mut file, 4, &(riff_size as u32).to_le_bytes())?;
            put(
                &mut file,
                self.data_size_at,
                &(self.data_bytes as u32).to_le_bytes(),
            )?;
            if let Some(at) = self.fact_at {
                put(
                    &mut file,
                    at,
                    &(self.frames.min(u32::MAX as u64) as u32).to_le_bytes(),
                )?;
            }
        }
        file.sync_all()?;
        drop(file);
        std::fs::rename(&self.part, &self.dest)?;
        self.done = true;
        Ok(self.frames)
    }
}

impl Drop for WavWriter {
    /// A writer dropped before `finish` (or after an error) removes its
    /// partial file.
    fn drop(&mut self) {
        if !self.done {
            drop(self.out.take());
            let _ = std::fs::remove_file(&self.part);
        }
    }
}

/// Write a whole file at once.
pub fn write_file(
    path: &Path,
    rate: u32,
    chans: &[&[f32]],
    format: SampleFormat,
    meta: &WavMeta,
) -> io::Result<()> {
    let mut w = WavWriter::create(path, rate, chans.len() as u16, format, meta)?;
    w.write(chans)?;
    w.finish().map(|_| ())
}

/// A plain WAV without metadata, for files handed to other tools.
pub(crate) fn write_plain(
    path: &Path,
    rate: u32,
    chans: &[&[f32]],
    format: SampleFormat,
) -> io::Result<()> {
    let mut w = WavWriter::create_ext(path, rate, chans.len() as u16, format, None, RIFF_LIMIT)?;
    w.write(chans)?;
    w.finish().map(|_| ())
}

// ------------------------------------------------------------------ reading

/// What a WAV file holds, from its headers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WavInfo {
    pub rate: u32,
    pub channels: u16,
    /// Valid bits per sample (the EXTENSIBLE valid bits when given).
    pub bits: u16,
    pub float: bool,
    pub frames: u64,
    /// RF64 or BW64 (64-bit sizes in ds64).
    pub rf64: bool,
    /// bext, LIST/INFO and the ISRC (axml first, else an INFO ISRC that
    /// has the ISRC shape).
    pub meta: WavMeta,
    pub has_bext: bool,
}

/// The headers and where the samples are, for the decoder.
#[derive(Clone, Debug, Default)]
pub(crate) struct Scan {
    pub info: WavInfo,
    /// 1 PCM, 3 float (EXTENSIBLE resolved).
    pub tag: u16,
    /// Bits per sample in the file (the container size).
    pub container_bits: u16,
    pub block_align: u16,
    pub data_offset: u64,
    pub data_len: u64,
    /// "BW64" files are RF64 under the ITU name.
    pub bw64: bool,
}

fn le16(d: &[u8], i: usize) -> Option<u16> {
    d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn le32(d: &[u8], i: usize) -> Option<u32> {
    d.get(i..i + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn le64(d: &[u8], i: usize) -> Option<u64> {
    d.get(i..i + 8).map(|b| {
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        u64::from_le_bytes(a)
    })
}

/// Text from a chunk: UTF-8 when valid, else Latin-1; cut at the first NUL.
fn text(b: &[u8]) -> String {
    let b = match b.iter().position(|&x| x == 0) {
        Some(n) => &b[..n],
        None => b,
    };
    match std::str::from_utf8(b) {
        Ok(s) => s.trim().to_string(),
        Err(_) => b
            .iter()
            .map(|&x| x as char)
            .collect::<String>()
            .trim()
            .to_string(),
    }
}

fn parse_bext(b: &[u8], m: &mut WavMeta) {
    if b.len() < 348 {
        return;
    }
    m.description = text(&b[0..256]);
    m.originator = text(&b[256..288]);
    m.originator_reference = text(&b[288..320]);
    m.origination_date = text(&b[320..330]);
    m.origination_time = text(&b[330..338]);
    m.time_reference = le64(b, 338).unwrap_or(0);
    let version = le16(b, 346).unwrap_or(0);
    if version >= 2 && b.len() >= 602 {
        let get = |i: usize| -> Option<f32> {
            let v = le16(b, i)? as i16;
            (v != 0x7fff).then_some(v as f32 / 100.0)
        };
        m.loudness_lufs = get(412);
        m.loudness_range = get(414);
        m.true_peak_dbtp = get(416);
        m.max_momentary = get(418);
        m.max_short_term = get(420);
    }
    if b.len() > 602 {
        m.coding_history = text(&b[602..]);
    }
}

/// LIST/INFO entries into `m`; gives the INFO ISRC entry.
fn parse_info(b: &[u8], m: &mut WavMeta) -> String {
    let mut isrc = String::new();
    if !b.starts_with(b"INFO") {
        return isrc;
    }
    let mut p = 4;
    while p + 8 <= b.len() {
        let id = &b[p..p + 4];
        let size = le32(b, p + 4).unwrap_or(0) as usize;
        let start = p + 8;
        let v = text(&b[start..start.saturating_add(size).min(b.len())]);
        match id {
            b"INAM" => m.title = v,
            b"IART" => m.artist = v,
            b"IPRD" => m.album = v,
            b"IGNR" => m.genre = v,
            b"ICRD" => m.date = v,
            b"ICMT" => m.comment = v,
            b"ITRK" | b"IPRT" if m.track.is_empty() => m.track = v,
            b"ICOP" => m.copyright = v,
            b"ISRC" => isrc = v,
            _ => {}
        }
        p = start.saturating_add(size).saturating_add(size & 1);
    }
    isrc
}

/// The ISRC from an axml chunk (Tech 3352: "ISRC:" in a dc:identifier).
pub(crate) fn axml_isrc(b: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(b);
    let mut rest = &s[..];
    while let Some(i) = rest.find("<dc:identifier") {
        rest = &rest[i..];
        let body = &rest[rest.find('>')? + 1..];
        let end = body.find('<').unwrap_or(body.len());
        let v = body[..end].trim();
        if let Some(code) = v.strip_prefix("ISRC:").and_then(normalize_isrc) {
            return Some(code);
        }
        rest = body;
    }
    None
}

/// Chunks larger than this (other than data) are skipped, not read.
const MAX_META_CHUNK: u64 = 64 << 20;

pub(crate) fn scan<R: Read + Seek>(r: &mut R) -> Result<Scan, String> {
    let file_len = r
        .seek(SeekFrom::End(0))
        .map_err(|_| "cannot read the file")?;
    r.seek(SeekFrom::Start(0))
        .map_err(|_| "cannot read the file")?;
    let mut head = [0u8; 12];
    r.read_exact(&mut head).map_err(|_| "not a WAV file")?;
    let rf64 = match &head[0..4] {
        b"RIFF" => false,
        b"RF64" | b"BW64" => true,
        _ => return Err("not a WAV file".into()),
    };
    if &head[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let mut s = Scan {
        bw64: &head[0..4] == b"BW64",
        ..Default::default()
    };
    s.info.rf64 = rf64;
    let mut ds_data: Option<u64> = None;
    let mut ds_frames: Option<u64> = None;
    let mut ds_table: Vec<([u8; 4], u64)> = Vec::new();
    let mut fmt: Option<Vec<u8>> = None;
    let mut data: Option<(u64, u64)> = None;
    let mut fact: Option<u32> = None;
    let mut info_isrc = String::new();
    let mut axml: Option<String> = None;
    let mut pos = 12u64;
    while pos + 8 <= file_len {
        r.seek(SeekFrom::Start(pos))
            .map_err(|_| "cannot read the file")?;
        let mut h = [0u8; 8];
        if r.read_exact(&mut h).is_err() {
            break;
        }
        let id: [u8; 4] = [h[0], h[1], h[2], h[3]];
        let mut size = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as u64;
        if rf64 && size == 0xffff_ffff {
            if &id == b"data" {
                size = ds_data.unwrap_or(size);
            } else if let Some(&(_, v)) = ds_table.iter().find(|(t, _)| *t == id) {
                size = v;
            }
        }
        let body = pos + 8;
        let avail = file_len - body;
        if &id == b"data" {
            let len = size.min(avail);
            data = Some((body, len));
        } else if size <= MAX_META_CHUNK
            && matches!(
                &id,
                b"fmt " | b"ds64" | b"bext" | b"LIST" | b"axml" | b"fact"
            )
        {
            let n = size.min(avail) as usize;
            let mut b = vec![0u8; n];
            r.read_exact(&mut b).map_err(|_| "cannot read the file")?;
            match &id {
                b"fmt " => fmt = Some(b),
                b"ds64" if rf64 => {
                    ds_data = le64(&b, 8);
                    ds_frames = le64(&b, 16);
                    let count = le32(&b, 24).unwrap_or(0) as usize;
                    for k in 0..count.min(64) {
                        let at = 28 + k * 12;
                        if let (Some(t), Some(v)) = (b.get(at..at + 4), le64(&b, at + 4)) {
                            ds_table.push(([t[0], t[1], t[2], t[3]], v));
                        }
                    }
                }
                b"bext" => {
                    s.info.has_bext = true;
                    parse_bext(&b, &mut s.info.meta);
                }
                b"LIST" => {
                    let v = parse_info(&b, &mut s.info.meta);
                    if !v.is_empty() {
                        info_isrc = v;
                    }
                }
                b"axml" => {
                    if axml.is_none() {
                        axml = axml_isrc(&b);
                    }
                }
                b"fact" => fact = le32(&b, 0),
                _ => {}
            }
        }
        let next = body.saturating_add(size).saturating_add(size & 1);
        if next <= pos {
            break;
        }
        pos = next;
    }
    let f = fmt.ok_or("WAV without a format")?;
    let mut tag = le16(&f, 0).ok_or("broken WAV format")?;
    let ch = le16(&f, 2).ok_or("broken WAV format")?;
    let rate = le32(&f, 4).ok_or("broken WAV format")?;
    let align = le16(&f, 12).ok_or("broken WAV format")?;
    let bits = le16(&f, 14).ok_or("broken WAV format")?;
    let mut valid = bits;
    if tag == 0xfffe {
        // WAVE_FORMAT_EXTENSIBLE: the real format is the GUID's first two bytes.
        tag = le16(&f, 24).ok_or("broken WAV format")?;
        let v = le16(&f, 18).unwrap_or(0);
        if v > 0 && v <= bits {
            valid = v;
        }
    }
    let (data_offset, data_len) = data.ok_or("WAV without data")?;
    if ch == 0 || rate == 0 {
        return Err("unsupported WAV".into());
    }
    let block = if align > 0 {
        align
    } else {
        ch.saturating_mul(bits.div_ceil(8))
    };
    if block == 0 {
        return Err("unsupported WAV".into());
    }
    let mut frames = data_len / block as u64;
    // A float file's fact chunk (or ds64 sample count) only ever shortens
    // the length: never trust it past the data.
    if let Some(n) = ds_frames.filter(|&n| n > 0) {
        frames = frames.min(n);
    } else if let Some(n) = fact.filter(|&n| n != u32::MAX && n > 0 && tag != 1) {
        frames = frames.min(n as u64);
    }
    s.info.rate = rate;
    s.info.channels = ch;
    s.info.bits = valid;
    s.info.float = tag == 3;
    s.info.frames = frames;
    s.info.meta.isrc = axml
        .or_else(|| normalize_isrc(&info_isrc))
        .unwrap_or_default();
    s.tag = tag;
    s.container_bits = bits;
    s.block_align = block;
    s.data_offset = data_offset;
    s.data_len = data_len;
    Ok(s)
}

/// The format and metadata of a WAV, RF64 or BW64 file, from its headers
/// only (the samples are skipped).
pub fn read_info(path: &Path) -> Result<WavInfo, String> {
    let f = File::open(path).map_err(|e| format!("cannot open the file: {e}"))?;
    let mut r = io::BufReader::with_capacity(64 << 10, f);
    scan(&mut r).map(|s| s.info)
}

/// The same from bytes in memory.
pub fn read_info_bytes(bytes: &[u8]) -> Result<WavInfo, String> {
    scan(&mut io::Cursor::new(bytes)).map(|s| s.info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nirumasterlab-wav-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Samples on the integer grid of `bits` (or any value for float).
    fn signal(n: usize, bits: u32, seed: u32) -> Vec<f32> {
        let mut x = seed.wrapping_mul(2_654_435_761) | 1;
        (0..n)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                let v = ((i as f32 * 0.03).sin() * 0.7) + ((x % 1000) as f32 / 1000.0 - 0.5) * 0.2;
                if bits == 32 {
                    v
                } else {
                    let full = (1u32 << (bits - 1)) as f32;
                    (v * full).round() / full
                }
            })
            .collect()
    }

    fn full_meta() -> WavMeta {
        WavMeta {
            title: "Svart katedral".into(),
            artist: "NIRU".into(),
            album: "Mörkt ljus".into(),
            genre: "Doom".into(),
            date: "2026-11-30".into(),
            comment: "Mastered".into(),
            track: "3".into(),
            isrc: "se-abc-26-00001".into(),
            copyright: "(p) 2026 NIRU".into(),
            description: "Final master, Åsa's mix".into(),
            originator: "NIRUMASTERLAB".into(),
            originator_reference: "NML0001".into(),
            origination_date: "2026-11-30".into(),
            origination_time: "12:34:56".into(),
            time_reference: 0x1_2345_6789,
            coding_history: "A=PCM,F=48000,W=24,M=stereo,T=NIRUMASTERLAB\r\n".into(),
            loudness_lufs: Some(-14.03),
            loudness_range: Some(6.5),
            true_peak_dbtp: Some(-1.0),
            max_momentary: Some(-8.25),
            max_short_term: None,
        }
    }

    #[test]
    fn bit_exact_round_trip() {
        let d = dir("exact");
        for (format, bits) in [
            (SampleFormat::Int16, 16),
            (SampleFormat::Int24, 24),
            (SampleFormat::Float32, 32),
        ] {
            for nch in [1usize, 2, 3] {
                // 1001 frames: odd data size for 24-bit mono.
                let chans: Vec<Vec<f32>> =
                    (0..nch).map(|c| signal(1001, bits, c as u32 + 7)).collect();
                let refs: Vec<&[f32]> = chans.iter().map(|c| c.as_slice()).collect();
                let p = d.join(format!("t{bits}_{nch}.wav"));
                write_file(&p, 44100, &refs, format, &WavMeta::default()).unwrap();
                let bytes = std::fs::read(&p).unwrap();
                assert_eq!(bytes.len() % 2, 0, "even file size");
                assert_eq!(
                    le32(&bytes, 4).unwrap() as usize,
                    bytes.len() - 8,
                    "RIFF size"
                );
                let info = read_info(&p).unwrap();
                assert_eq!(
                    (info.rate, info.channels, info.bits, info.frames, info.rf64),
                    (44100, nch as u16, bits as u16, 1001, false)
                );
                assert_eq!(info.float, bits == 32);
                assert!(info.has_bext);
                assert_eq!(
                    info.meta.coding_history,
                    coding_history_line(44100, nch as u16, format).trim()
                );
                let dec = crate::decode::decode_file(&p).unwrap();
                assert_eq!(dec.bits, bits);
                assert_eq!(dec.file_channels, nch);
                for (a, b) in dec.channels.iter().zip(&chans) {
                    assert_eq!(a, b, "{bits} bit, {nch} ch");
                }
                assert!(!d.join(format!("t{bits}_{nch}.wav.part")).exists());
            }
        }
        // Clamping and rounding of off-grid and out-of-range values.
        let p = d.join("clamp.wav");
        let x = [2.0f32, -2.0, 0.4 / 32768.0, 0.6 / 32768.0, f32::NAN];
        write_file(&p, 48000, &[&x], SampleFormat::Int16, &WavMeta::default()).unwrap();
        let dec = crate::decode::decode_file(&p).unwrap();
        assert_eq!(
            dec.channels[0],
            vec![32767.0 / 32768.0, -1.0, 0.0, 1.0 / 32768.0, 0.0]
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn metadata_reads_back() {
        let d = dir("meta");
        let p = d.join("m.wav");
        let meta = full_meta();
        let l = signal(500, 24, 1);
        write_file(&p, 48000, &[&l, &l], SampleFormat::Int24, &meta).unwrap();
        let info = read_info(&p).unwrap();
        let m = &info.meta;
        assert_eq!(m.title, "Svart katedral");
        assert_eq!(m.album, "Mörkt ljus");
        assert_eq!(m.artist, "NIRU");
        assert_eq!(m.genre, "Doom");
        assert_eq!(m.date, "2026-11-30");
        assert_eq!(m.comment, "Mastered");
        assert_eq!(m.track, "3");
        assert_eq!(m.copyright, "(p) 2026 NIRU");
        assert_eq!(m.isrc, "SEABC2600001");
        assert_eq!(m.description, "Final master, Asa's mix");
        assert_eq!(m.originator, "NIRUMASTERLAB");
        assert_eq!(m.originator_reference, "NML0001");
        assert_eq!(m.origination_date, "2026-11-30");
        assert_eq!(m.origination_time, "12:34:56");
        assert_eq!(m.time_reference, 0x1_2345_6789);
        assert_eq!(
            m.coding_history,
            "A=PCM,F=48000,W=24,M=stereo,T=NIRUMASTERLAB"
        );
        assert_eq!(m.loudness_lufs, Some(-14.03));
        assert_eq!(m.loudness_range, Some(6.5));
        assert_eq!(m.true_peak_dbtp, Some(-1.0));
        assert_eq!(m.max_momentary, Some(-8.25));
        assert_eq!(m.max_short_term, None);
        let bytes = std::fs::read(&p).unwrap();
        let has = |pat: &[u8]| bytes.windows(pat.len()).any(|w| w == pat);
        assert!(has(b"ISFTNIRUMASTERLAB") || has(b"ISFT\x0e\0\0\0NIRUMASTERLAB"));
        assert!(has(b"<dc:identifier>ISRC:SEABC2600001</dc:identifier>"));
        // Every chunk starts at an even offset and the walk ends exactly
        // at the end of the file.
        let mut pos = 12usize;
        while pos + 8 <= bytes.len() {
            assert_eq!(pos % 2, 0);
            let size = le32(&bytes, pos + 4).unwrap() as usize;
            pos += 8 + size + (size & 1);
        }
        assert_eq!(pos, bytes.len());
        // The INFO ISRC alone is used when it has the ISRC shape, and an
        // INFO "source" text is not taken for one.
        let mut info_only = bytes.clone();
        let at = info_only.windows(4).position(|w| w == b"axml").unwrap();
        info_only[at..at + 4].copy_from_slice(b"xaml");
        assert_eq!(
            read_info_bytes(&info_only).unwrap().meta.isrc,
            "SEABC2600001"
        );
        let at = info_only
            .windows(12)
            .position(|w| w == b"SEABC2600001")
            .unwrap();
        info_only[at..at + 12].copy_from_slice(b"Studio tapes");
        assert_eq!(read_info_bytes(&info_only).unwrap().meta.isrc, "");
        // A bad ISRC is refused before anything is written.
        let bad = WavMeta {
            isrc: "nope".into(),
            ..WavMeta::default()
        };
        let q = d.join("bad.wav");
        assert!(write_file(&q, 48000, &[&l], SampleFormat::Int16, &bad).is_err());
        assert!(!q.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn isrc_shapes() {
        assert_eq!(
            normalize_isrc("SE-ABC-26-00001").as_deref(),
            Some("SEABC2600001")
        );
        assert_eq!(
            normalize_isrc("ISRC:usrc17607839").as_deref(),
            Some("USRC17607839")
        );
        assert_eq!(
            normalize_isrc("US-S1Z-99-00001").as_deref(),
            Some("USS1Z9900001")
        );
        assert!(normalize_isrc("1SABC2600001").is_none());
        assert!(normalize_isrc("SEABC260001").is_none());
        assert!(normalize_isrc("SEABC26X0001").is_none());
        assert!(normalize_isrc("").is_none());
    }

    #[test]
    fn rf64_when_past_the_limit() {
        let d = dir("rf64");
        let p = d.join("big.wav");
        let l = signal(3001, 24, 3);
        let r = signal(3001, 24, 4);
        for format in [SampleFormat::Int24, SampleFormat::Float32] {
            let mut w =
                WavWriter::create_ext(&p, 96000, 2, format, Some(&full_meta()), 4000).unwrap();
            w.write(&[&l[..1000], &r[..1000]]).unwrap();
            w.write(&[&l[1000..], &r[1000..]]).unwrap();
            assert_eq!(w.finish().unwrap(), 3001);
            let bytes = std::fs::read(&p).unwrap();
            assert_eq!(&bytes[0..4], b"RF64");
            assert_eq!(le32(&bytes, 4), Some(u32::MAX));
            assert_eq!(&bytes[12..16], b"ds64");
            assert_eq!(le64(&bytes, 20), Some(bytes.len() as u64 - 8));
            assert_eq!(le64(&bytes, 36), Some(3001));
            let info = read_info(&p).unwrap();
            assert!(info.rf64);
            assert_eq!((info.frames, info.rate), (3001, 96000));
            assert_eq!(info.meta.isrc, "SEABC2600001");
            let dec = crate::decode::decode_file(&p).unwrap();
            assert_eq!(dec.format, "RF64");
            assert_eq!(dec.channels[0], l);
            assert_eq!(dec.channels[1], r);
            let pr = crate::decode::probe(&p).unwrap();
            assert_eq!((pr.frames, pr.channels, pr.rate), (3001, 2, 96000));
            if have_ffprobe() {
                let (rate, ch, bits, _) = ffprobe(&p).unwrap();
                assert_eq!((rate, ch), (96000, 2));
                assert_eq!(
                    bits,
                    if format == SampleFormat::Int24 {
                        24
                    } else {
                        32
                    }
                );
            }
        }
        // Under the limit it stays RIFF.
        let mut w =
            WavWriter::create_ext(&p, 96000, 2, SampleFormat::Int16, None, 1 << 20).unwrap();
        w.write(&[&l, &r]).unwrap();
        w.finish().unwrap();
        assert_eq!(&std::fs::read(&p).unwrap()[0..4], b"RIFF");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn errors_and_cleanup() {
        let d = dir("err");
        let p = d.join("x.wav");
        let l = [0.0f32; 10];
        let mut w =
            WavWriter::create(&p, 48000, 2, SampleFormat::Int16, &WavMeta::default()).unwrap();
        assert!(w.write(&[&l]).is_err());
        assert!(w.write(&[&l, &l[..5]]).is_err());
        w.write(&[&l, &l]).unwrap();
        drop(w);
        assert!(!p.exists());
        assert!(!d.join("x.wav.part").exists());
        assert!(WavWriter::create(&p, 0, 2, SampleFormat::Int16, &WavMeta::default()).is_err());
        assert!(read_info(&d.join("missing.wav")).is_err());
        assert!(read_info_bytes(b"RIFF\0\0\0\0WAVE").is_err());
        assert!(read_info_bytes(b"hello").is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn have_ffprobe() -> bool {
        Command::new("ffprobe")
            .arg("-version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    /// (rate, channels, bits, title) as ffprobe sees them.
    fn ffprobe(p: &Path) -> Option<(u32, u32, u32, String)> {
        let out = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=sample_rate,channels,bits_per_sample,bits_per_raw_sample:format_tags",
                "-of",
                "default=noprint_wrappers=1",
            ])
            .arg(p)
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let t = String::from_utf8_lossy(&out.stdout).to_string();
        let mut r = (0, 0, 0, String::new());
        for line in t.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k {
                "sample_rate" => r.0 = v.parse().ok()?,
                "channels" => r.1 = v.parse().ok()?,
                "bits_per_sample" => r.2 = r.2.max(v.parse().unwrap_or(0)),
                "TAG:title" => r.3 = v.to_string(),
                _ => {}
            }
        }
        Some(r)
    }

    #[test]
    fn ffprobe_reads_the_files() {
        if !have_ffprobe() {
            eprintln!("note: ffprobe not found, skipping the ffprobe check");
            return;
        }
        let d = dir("ffprobe");
        let meta = full_meta();
        for (format, bits) in [
            (SampleFormat::Int16, 16),
            (SampleFormat::Int24, 24),
            (SampleFormat::Float32, 32),
        ] {
            for nch in [1usize, 2, 6] {
                let chans: Vec<Vec<f32>> = (0..nch).map(|c| signal(4800, 24, c as u32)).collect();
                let refs: Vec<&[f32]> = chans.iter().map(|c| c.as_slice()).collect();
                let p = d.join(format!("f{bits}_{nch}.wav"));
                write_file(&p, 48000, &refs, format, &meta).unwrap();
                let (rate, ch, b, title) = ffprobe(&p).expect("ffprobe failed");
                assert_eq!((rate, ch, b), (48000, nch as u32, bits), "{bits} {nch}");
                assert_eq!(title, "Svart katedral");
                // ffprobe also sees the INFO ISRC and the bext fields.
                let out = Command::new("ffprobe")
                    .args(["-v", "error", "-show_entries", "format_tags", "-of", "flat"])
                    .arg(&p)
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
                let t = String::from_utf8_lossy(&out.stdout);
                assert!(t.contains("SEABC2600001"), "{t}");
                assert!(t.contains("NML0001"), "{t}");
                assert!(t.contains("time_reference=\"4886718345\""), "{t}");
            }
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn cue_points_read_back() {
        let d = dir("cues");
        let p = d.join("album.wav");
        let cues = vec![
            CuePoint {
                id: 1,
                frame: 0,
                label: "Svart katedral".into(),
            },
            CuePoint {
                id: 2,
                frame: 48_123,
                label: "Åsa, index 2".into(),
            },
        ];
        let l = signal(100_000, 24, 3);
        let mut w =
            WavWriter::create_with_cues(&p, 48000, 2, SampleFormat::Int24, &full_meta(), &cues)
                .unwrap();
        w.write(&[&l, &l]).unwrap();
        w.finish().unwrap();
        assert_eq!(read_cues(&p).unwrap(), cues);
        let info = read_info(&p).unwrap();
        assert_eq!(info.frames, 100_000);
        assert_eq!(info.meta.title, "Svart katedral");
        // ffprobe still reads the file.
        if have_ffprobe() {
            assert!(ffprobe(&p).is_some());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}

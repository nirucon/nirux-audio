//! Audio file decoding for importing mixes, adapted from NIRUSAMPLE
//! (plugins/nirusample/src/decode.rs and wav.rs, which came from NIRUNAM).
//!
//! WAV, RF64 and BW64 are read here (through `crate::wav`'s chunk scanner)
//! and streamed from the file in blocks. FLAC is decoded with `claxon`
//! (Apache-2.0), Ogg Vorbis with `lewton` (MIT or Apache-2.0) and its `ogg`
//! container reader (BSD-3-Clause, with `byteorder`, Unlicense or MIT, and
//! `tinyvec`, Zlib or Apache-2.0 or MIT), MP3 with `nanomp3` (MIT or
//! Apache-2.0, a Rust port of minimp3, CC0). AIFF and AIFC are read here.
//! Everything else is handed to `ffmpeg` when it is on PATH, and so is a
//! native format that fails to decode.
//!
//! The content decides the format (RIFF/RF64/BW64 WAVE, fLaC, OggS,
//! FORM/AIFF or AIFC, an ID3v2 tag or an MPEG frame header); the file
//! extension is only used when the content says nothing. Files longer
//! than [`MAX_SECONDS`] are refused rather than cut, so a master is never
//! silently shortened.
//!
//! ffmpeg runs at the file's own rate: `ffprobe` asks for the rate, the
//! channel count, the bit depth and the tags of the first audio stream,
//! and ffmpeg is told to keep them (`-ar RATE -ac 1|2`). Without ffprobe,
//! or when it gives nothing usable, ffmpeg resamples to 48 kHz stereo.
//!
//! The ISRC is taken from the BWF axml chunk (or an INFO ISRC with the
//! ISRC shape), an ID3v2 TSRC frame, a Vorbis comment ISRC (FLAC, Ogg) or
//! the tags ffprobe reports.
use crate::codec::{have_ffmpeg, run_tool};
use crate::wav;
use std::ffi::OsString;
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// Extensions decoded natively (lower case, no dot).
pub const EXTS: &[&str] = &[
    "wav", "wave", "bwf", "rf64", "flac", "mp3", "aif", "aiff", "aifc", "ogg", "oga",
];
/// More extensions tried through ffmpeg when it is on PATH.
pub const FFMPEG_EXTS: &[&str] = &[
    "m4a", "aac", "alac", "opus", "wma", "mp4", "webm", "mka", "ape", "wv", "caf", "w64", "dsf",
];

/// The longest file imported, in seconds (6 hours).
pub const MAX_SECONDS: u64 = 6 * 3600;
/// The largest compressed file (MP3, Ogg, AIFF) read into memory.
const MAX_READ: u64 = 4 << 30;
/// How long ffprobe and ffmpeg may run.
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);
const FFMPEG_TIMEOUT: Duration = Duration::from_secs(900);
/// The rate ffmpeg resamples to when ffprobe gives nothing.
const FFMPEG_RATE: u32 = 48_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    pub rate: u32,
    /// One or two channels (more in the file: the first two; equal lengths).
    pub channels: Vec<Vec<f32>>,
    /// Channels in the file.
    pub file_channels: usize,
    /// Source bit depth, 0 for lossy or unknown.
    pub bits: u32,
    /// "WAV", "RF64", "BW64", "FLAC", "Ogg Vorbis", "MP3", "AIFF" or "ffmpeg".
    pub format: &'static str,
    /// From BWF axml/INFO, ID3 TSRC or a Vorbis comment, else empty.
    pub isrc: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub rate: u32,
    pub channels: usize,
    pub frames: u64,
    pub bits: u32,
    pub format: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Wav,
    Flac,
    Ogg,
    Mp3,
    Aiff,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Wav => "WAV",
            Kind::Flac => "FLAC",
            Kind::Ogg => "Ogg Vorbis",
            Kind::Mp3 => "MP3",
            Kind::Aiff => "AIFF",
        }
    }
}

fn be16(d: &[u8], i: usize) -> Option<u16> {
    d.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

fn be32(d: &[u8], i: usize) -> Option<u32> {
    d.get(i..i + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

// ------------------------------------------------------------------ ID3v2

/// The length of an ID3v2 tag at the start (0 when there is none).
pub(crate) fn id3_len(d: &[u8]) -> usize {
    if d.len() < 10 || &d[0..3] != b"ID3" || d[6..10].iter().any(|b| b & 0x80 != 0) {
        return 0;
    }
    let size = d[6..10]
        .iter()
        .fold(0usize, |a, &b| (a << 7) | (b & 0x7f) as usize);
    let footer = if d[5] & 0x10 != 0 { 10 } else { 0 };
    (10 + size + footer).min(d.len())
}

fn syncsafe(b: &[u8]) -> usize {
    b.iter()
        .fold(0usize, |a, &x| (a << 7) | (x & 0x7f) as usize)
}

/// Undo ID3 unsynchronisation (0xFF 0x00 becomes 0xFF).
fn unsync(d: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(d.len());
    let mut i = 0;
    while i < d.len() {
        out.push(d[i]);
        if d[i] == 0xff && d.get(i + 1) == Some(&0) {
            i += 1;
        }
        i += 1;
    }
    out
}

/// Decode an ID3v2 text frame body (encoding byte and text); the first
/// of several NUL-separated values.
pub(crate) fn id3_text(body: &[u8]) -> String {
    let Some((&enc, t)) = body.split_first() else {
        return String::new();
    };
    let s = match enc {
        0 => t.iter().map(|&b| b as char).collect::<String>(),
        1 | 2 => {
            let mut be = enc == 2;
            let mut t = t;
            if t.len() >= 2 {
                if t[0] == 0xff && t[1] == 0xfe {
                    be = false;
                    t = &t[2..];
                } else if t[0] == 0xfe && t[1] == 0xff {
                    be = true;
                    t = &t[2..];
                }
            }
            let u: Vec<u16> = t
                .chunks_exact(2)
                .map(|c| {
                    if be {
                        u16::from_be_bytes([c[0], c[1]])
                    } else {
                        u16::from_le_bytes([c[0], c[1]])
                    }
                })
                .collect();
            String::from_utf16_lossy(&u)
        }
        _ => String::from_utf8_lossy(t).into_owned(),
    };
    s.split('\0').next().unwrap_or("").trim().to_string()
}

/// The frames of an ID3v2.2, 2.3 or 2.4 tag at the start of `d`, as
/// (four letter id, body). v2.2 ids are mapped to their v2.3 names for the
/// frames this crate reads (TT2, TP1, TAL, TRC, PIC are TIT2, TPE1, TALB,
/// TSRC, APIC).
pub(crate) fn id3_frames(d: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let len = id3_len(d);
    if len < 10 {
        return out;
    }
    let ver = d[3];
    let flags = d[5];
    let mut tag = d[10..len].to_vec();
    if flags & 0x80 != 0 && ver < 4 {
        tag = unsync(&tag);
    }
    let mut p = 0;
    if flags & 0x40 != 0 && ver >= 3 {
        // Extended header: v2.3 size excludes itself, v2.4 includes it.
        let n = if ver == 3 {
            be32(&tag, 0).unwrap_or(0) as usize + 4
        } else {
            syncsafe(tag.get(0..4).unwrap_or(&[]))
        };
        p = n;
    }
    let (idlen, hdr) = if ver == 2 { (3, 6) } else { (4, 10) };
    while p + hdr <= tag.len() {
        let id = &tag[p..p + idlen];
        if id[0] == 0 {
            break;
        }
        let size = match ver {
            2 => (tag[p + 3] as usize) << 16 | (tag[p + 4] as usize) << 8 | tag[p + 5] as usize,
            3 => be32(&tag, p + 4).unwrap_or(0) as usize,
            _ => syncsafe(&tag[p + 4..p + 8]),
        };
        let fflags = if ver >= 3 { tag[p + 9] } else { 0 };
        let start = p + hdr;
        let end = start.saturating_add(size).min(tag.len());
        let mut body = tag[start..end].to_vec();
        if ver == 4 {
            if fflags & 0x01 != 0 && body.len() >= 4 {
                body.drain(0..4); // data length indicator
            }
            if fflags & 0x02 != 0 {
                body = unsync(&body);
            }
        }
        let name = String::from_utf8_lossy(id).into_owned();
        let name = match name.as_str() {
            "TT2" => "TIT2".into(),
            "TP1" => "TPE1".into(),
            "TAL" => "TALB".into(),
            "TRC" => "TSRC".into(),
            "PIC" => "APIC".into(),
            _ => name,
        };
        // Compressed or encrypted frames (v2.3 flags 0x80 / 0x40) are skipped.
        let skip = ver == 3 && fflags & 0xc0 != 0;
        if !skip {
            out.push((name, body));
        }
        if end <= p {
            break;
        }
        p = end;
    }
    out
}

fn id3_isrc(d: &[u8]) -> String {
    id3_frames(d)
        .into_iter()
        .find(|(id, _)| id == "TSRC")
        .map(|(_, b)| id3_text(&b))
        .and_then(|s| wav::normalize_isrc(&s))
        .unwrap_or_default()
}

// ------------------------------------------------------------------ MPEG

/// An MPEG audio frame header (layer III only for the sizes).
#[derive(Clone, Copy, Debug)]
struct MpegHeader {
    mpeg1: bool,
    layer3: bool,
    mono: bool,
    crc: bool,
    rate: u32,
    /// Frame length in bytes (layer III), 0 otherwise.
    len: usize,
}

fn mpeg_header(d: &[u8]) -> Option<MpegHeader> {
    let b = d.get(0..4)?;
    if b[0] != 0xff || b[1] & 0xe0 != 0xe0 {
        return None;
    }
    let version = (b[1] >> 3) & 3; // 0 MPEG 2.5, 1 reserved, 2 MPEG 2, 3 MPEG 1
    let layer = (b[1] >> 1) & 3; // 1 III, 2 II, 3 I
    let br = (b[2] >> 4) as usize;
    let sr = ((b[2] >> 2) & 3) as usize;
    if version == 1 || layer == 0 || br == 0 || br == 15 || sr == 3 {
        return None;
    }
    let mpeg1 = version == 3;
    let layer3 = layer == 1;
    let rate = [44_100usize, 48_000, 32_000][sr]
        >> match version {
            3 => 0,
            2 => 1,
            _ => 2,
        };
    let mut len = 0;
    if layer3 {
        const BR1: [usize; 15] = [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ];
        const BR2: [usize; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
        let pad = ((b[2] >> 1) & 1) as usize;
        len = if mpeg1 {
            144_000 * BR1[br] / rate + pad
        } else {
            72_000 * BR2[br] / rate + pad
        };
    }
    Some(MpegHeader {
        mpeg1,
        layer3,
        mono: b[3] >> 6 == 3,
        crc: b[1] & 1 == 0,
        rate: rate as u32,
        len,
    })
}

/// What the content says the file is, or the extension when it says nothing.
fn sniff(d: &[u8], ext: &str) -> Option<Kind> {
    if d.len() >= 12 && matches!(&d[0..4], b"RIFF" | b"RF64" | b"BW64") && &d[8..12] == b"WAVE" {
        return Some(Kind::Wav);
    }
    if d.starts_with(b"fLaC") {
        return Some(Kind::Flac);
    }
    if d.starts_with(b"OggS") {
        return Some(Kind::Ogg);
    }
    if d.len() >= 12 && &d[0..4] == b"FORM" && (&d[8..12] == b"AIFF" || &d[8..12] == b"AIFC") {
        return Some(Kind::Aiff);
    }
    if d.len() >= 10 && &d[0..3] == b"ID3" {
        // FLAC files sometimes carry an ID3v2 tag too; the head may not
        // reach past the tag, so the extension decides.
        let tag = id3_len(d);
        if tag > 0 && tag < d.len() {
            return Some(if d[tag..].starts_with(b"fLaC") {
                Kind::Flac
            } else {
                Kind::Mp3
            });
        }
        return Some(if ext.eq_ignore_ascii_case("flac") {
            Kind::Flac
        } else {
            Kind::Mp3
        });
    }
    if mpeg_header(d).is_some() {
        return Some(Kind::Mp3);
    }
    match ext.to_ascii_lowercase().as_str() {
        "wav" | "wave" | "bwf" | "rf64" => Some(Kind::Wav),
        "flac" => Some(Kind::Flac),
        "ogg" | "oga" => Some(Kind::Ogg),
        "mp3" | "mp2" | "mpga" => Some(Kind::Mp3),
        "aif" | "aiff" | "aifc" => Some(Kind::Aiff),
        _ => None,
    }
}

fn too_long(format: &str) -> String {
    format!("{format}: longer than {} hours", MAX_SECONDS / 3600)
}

fn cap(rate: u32) -> usize {
    (MAX_SECONDS.saturating_mul(rate as u64)).min(usize::MAX as u64) as usize
}

/// Cut the channels to equal lengths, check the length and that
/// something is left.
fn finish(
    rate: u32,
    mut channels: Vec<Vec<f32>>,
    file_channels: usize,
    bits: u32,
    format: &'static str,
    isrc: String,
) -> Result<Decoded, String> {
    channels.truncate(2);
    let len = channels.iter().map(|c| c.len()).min().unwrap_or(0);
    for c in channels.iter_mut() {
        c.truncate(len);
        for v in c.iter_mut() {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
    }
    if len == 0 {
        return Err(if format == "MP3" {
            "MP3: no audio frames".into()
        } else {
            format!("{format}: no audio")
        });
    }
    if !(1000..=1_536_000).contains(&rate) {
        return Err(format!("{format}: unsupported rate"));
    }
    if len > cap(rate) {
        return Err(too_long(format));
    }
    Ok(Decoded {
        rate,
        channels,
        file_channels,
        bits,
        format,
        isrc,
    })
}

// ------------------------------------------------------------------ WAV

fn wav_name(s: &wav::Scan) -> &'static str {
    if s.bw64 {
        "BW64"
    } else if s.info.rf64 {
        "RF64"
    } else {
        "WAV"
    }
}

type SampleReader = fn(&[u8]) -> f32;

fn wav_reader(tag: u16, bits: u16) -> Result<SampleReader, String> {
    Ok(match (tag, bits) {
        (1, 16) => |b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
        (1, 24) => |b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
        (1, 32) => {
            |b| (i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64 / 2_147_483_648.0) as f32
        }
        (3, 32) => |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        (3, 64) => |b| f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32,
        (1, 8) => |b| (b[0] as f32 - 128.0) / 128.0,
        _ => return Err(format!("unsupported WAV ({bits} bit, format {tag})")),
    })
}

/// Decode a WAV from a seekable reader, streaming the data chunk.
fn decode_wav<R: Read + Seek>(r: &mut R) -> Result<Decoded, String> {
    let s = wav::scan(r)?;
    let name = wav_name(&s);
    let read = wav_reader(s.tag, s.container_bits)?;
    let bytes = (s.container_bits / 8) as usize;
    let ch = s.info.channels as usize;
    let frame = s.block_align as usize;
    if frame < bytes * ch {
        return Err("broken WAV format".into());
    }
    if !(1000..=1_536_000).contains(&s.info.rate) {
        return Err(format!("{name}: unsupported rate"));
    }
    let frames = s.info.frames;
    if frames > cap(s.info.rate) as u64 {
        return Err(too_long(name));
    }
    let frames = frames as usize;
    let keep = ch.min(2);
    let mut channels: Vec<Vec<f32>> = (0..keep).map(|_| Vec::with_capacity(frames)).collect();
    r.seek(SeekFrom::Start(s.data_offset))
        .map_err(|_| "cannot read the file")?;
    let per_block = (1usize << 20) / frame.max(1) + 1;
    let mut buf = vec![0u8; per_block * frame];
    let mut done = 0usize;
    while done < frames {
        let n = per_block.min(frames - done);
        let want = n * frame;
        let mut got = 0;
        while got < want {
            match r.read(&mut buf[got..want]) {
                Ok(0) => break,
                Ok(k) => got += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return Err("cannot read the file".into()),
            }
        }
        let whole = got / frame;
        for f in 0..whole {
            let base = f * frame;
            for (c, out) in channels.iter_mut().enumerate() {
                let at = base + c * bytes;
                let v = read(&buf[at..at + bytes]);
                out.push(if v.is_finite() { v } else { 0.0 });
            }
        }
        done += whole;
        if whole < n {
            break; // truncated file: keep what is there
        }
    }
    let bits = s.info.bits as u32;
    let isrc = s.info.meta.isrc.clone();
    finish(s.info.rate, channels, ch, bits, name, isrc)
}

// ------------------------------------------------------------------ FLAC

fn decode_flac<R: Read>(r: R) -> Result<Decoded, String> {
    let mut reader = claxon::FlacReader::new(r).map_err(|_| "broken FLAC file".to_string())?;
    let info = reader.streaminfo();
    let bits = info.bits_per_sample;
    let nch = info.channels as usize;
    if !(4..=32).contains(&bits) || nch == 0 {
        return Err("unsupported FLAC".into());
    }
    let isrc = reader
        .get_tag("ISRC")
        .find_map(wav::normalize_isrc)
        .unwrap_or_default();
    let max = cap(info.sample_rate);
    if info.samples.unwrap_or(0) > max as u64 {
        return Err(too_long("FLAC"));
    }
    let scale = 1.0 / 2f64.powi(bits as i32 - 1);
    let keep = nch.min(2);
    let hint = info.samples.unwrap_or(0) as usize;
    let mut channels: Vec<Vec<f32>> = (0..keep).map(|_| Vec::with_capacity(hint)).collect();
    let mut buf = Vec::new();
    let mut frames = reader.blocks();
    let mut broken = false;
    loop {
        match frames.read_next_or_eof(buf) {
            Ok(Some(block)) => {
                if (block.channels() as usize) < keep {
                    broken = true;
                    break;
                }
                for (c, out) in channels.iter_mut().enumerate() {
                    out.extend(
                        block
                            .channel(c as u32)
                            .iter()
                            .map(|&v| (v as f64 * scale) as f32),
                    );
                }
                buf = block.into_buffer();
                if channels[0].len() > max {
                    return Err(too_long("FLAC"));
                }
            }
            Ok(None) => break,
            // A broken or truncated frame: keep what decoded before it.
            Err(_) => {
                broken = true;
                break;
            }
        }
    }
    if broken && channels[0].is_empty() {
        return Err("broken FLAC file".into());
    }
    finish(info.sample_rate, channels, nch, bits, "FLAC", isrc)
}

// ------------------------------------------------------------------ Ogg

fn decode_ogg(d: &[u8]) -> Result<Decoded, String> {
    if d.len() < 64 {
        return Err("broken Ogg file".into());
    }
    if d[..d.len().min(100)].windows(8).any(|w| w == b"OpusHead") {
        return Err("install ffmpeg for Ogg Opus".into());
    }
    let mut reader = lewton::inside_ogg::OggStreamReader::new(Cursor::new(d))
        .map_err(|_| "broken Ogg Vorbis file".to_string())?;
    let rate = reader.ident_hdr.audio_sample_rate;
    let nch = reader.ident_hdr.audio_channels as usize;
    if nch == 0 {
        return Err("broken Ogg Vorbis file".into());
    }
    let isrc = reader
        .comment_hdr
        .comment_list
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("ISRC"))
        .find_map(|(_, v)| wav::normalize_isrc(v))
        .unwrap_or_default();
    let max = cap(rate);
    let keep = nch.min(2);
    let mut channels: Vec<Vec<f32>> = vec![Vec::new(); keep];
    let mut broken = false;
    loop {
        match reader.read_dec_packet_generic::<Vec<Vec<f32>>>() {
            Ok(Some(pck)) => {
                // A chained file with fewer channels: stop there.
                if pck.len() < keep {
                    break;
                }
                for (out, src) in channels.iter_mut().zip(pck) {
                    out.extend(src);
                }
                if channels[0].len() > max {
                    return Err(too_long("Ogg Vorbis"));
                }
            }
            Ok(None) => break,
            Err(_) => {
                broken = true;
                break;
            }
        }
    }
    if broken && channels[0].is_empty() {
        return Err("broken Ogg Vorbis file".into());
    }
    // The last page's granule position is the true length: the decoder
    // gives the whole final block, padding included.
    if !broken {
        if let Some(g) = ogg_last_granule(&mut Cursor::new(d)) {
            if g > 0 && (g as usize) < channels[0].len() {
                for c in channels.iter_mut() {
                    c.truncate(g as usize);
                }
            }
        }
    }
    finish(rate, channels, nch, 0, "Ogg Vorbis", isrc)
}

/// The last granule position of an Ogg stream (the length in samples for
/// Vorbis), from the last page header in the final 64 KiB.
fn ogg_last_granule<R: Read + Seek>(r: &mut R) -> Option<u64> {
    let len = r.seek(SeekFrom::End(0)).ok()?;
    let start = len.saturating_sub(65_536);
    r.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    r.read_to_end(&mut tail).ok()?;
    let at = tail.windows(4).rposition(|w| w == b"OggS")?;
    let g = tail.get(at + 6..at + 14)?;
    let mut a = [0u8; 8];
    a.copy_from_slice(g);
    let v = u64::from_le_bytes(a);
    (v != u64::MAX).then_some(v)
}

// ------------------------------------------------------------------ MP3

/// Encoder delay and padding from a Xing/Info frame (LAME or Lavc tag), the
/// way minimp3_ex reads them: (frames, delay, padding) in samples, with
/// the 529 samples of decoder delay included.
fn xing(frame: &[u8], h: &MpegHeader) -> Option<(u64, usize, usize)> {
    let side = match (h.mpeg1, h.mono) {
        (true, false) => 32,
        (true, true) => 17,
        (false, false) => 17,
        (false, true) => 9,
    };
    let at = 4 + if h.crc { 2 } else { 0 } + side;
    let tag = frame.get(at..)?;
    if !(tag.starts_with(b"Xing") || tag.starts_with(b"Info")) {
        return None;
    }
    let flags = be32(tag, 4)?;
    if flags & 1 == 0 {
        return Some((0, 0, 0));
    }
    let frames = be32(tag, 8)? as u64;
    let mut p = 12;
    if flags & 2 != 0 {
        p += 4;
    }
    if flags & 4 != 0 {
        p += 100;
    }
    if flags & 8 != 0 {
        p += 4;
    }
    match tag.get(p) {
        Some(&b) if b != 0 => {
            let e = tag.get(p + 21..p + 24)?;
            let delay = ((e[0] as usize) << 4 | (e[1] as usize) >> 4) + 529;
            let padding = (((e[1] & 0xf) as usize) << 8 | e[2] as usize).saturating_sub(529);
            Some((frames, delay, padding))
        }
        _ => Some((frames, 0, 0)),
    }
}

/// The first MPEG header after the ID3 tag, its position, and the Xing
/// data when the first frame is an Info/Xing frame.
fn mp3_start(d: &[u8]) -> (usize, Option<MpegHeader>, Option<(u64, usize, usize)>) {
    let pos = id3_len(d);
    let Some(h) = mpeg_header(&d[pos.min(d.len())..]) else {
        return (pos, None, None);
    };
    if h.layer3 && h.len > 4 {
        if let Some(x) = d.get(pos..pos + h.len).and_then(|fr| xing(fr, &h)) {
            return (pos, Some(h), Some(x));
        }
    }
    (pos, Some(h), None)
}

fn decode_mp3(d: &[u8]) -> Result<Decoded, String> {
    // minimp3 is handed at most this much at a time (it wants several
    // frames and takes the length as an i32).
    const WINDOW: usize = 1 << 18;
    let isrc = id3_isrc(d);
    let (mut pos, h, x) = mp3_start(d);
    let spf = if h.map(|h| h.mpeg1).unwrap_or(true) {
        1152usize
    } else {
        576
    };
    let (mut frames_total, mut delay, mut padding) = (0u64, 0usize, 0usize);
    if let (Some(h), Some((f, de, pa))) = (h, x) {
        // The Xing/Info frame holds no audio: skip it.
        pos += h.len;
        (frames_total, delay, padding) = (f, de, pa);
    }
    let mut dec = nanomp3::Decoder::new();
    let mut pcm = vec![0.0f32; nanomp3::MAX_SAMPLES_PER_FRAME];
    let mut rate = 0u32;
    let mut nch = 0usize;
    let mut max = usize::MAX;
    let mut channels: Vec<Vec<f32>> = Vec::new();
    let mut skip = delay;
    while pos < d.len() {
        let end = pos.saturating_add(WINDOW).min(d.len());
        let (used, info) = dec.decode(&d[pos..end], &mut pcm);
        if used == 0 {
            break;
        }
        pos += used;
        let Some(info) = info else { continue };
        let ch = info.channels.num() as usize;
        if nch == 0 {
            nch = ch;
            rate = info.sample_rate;
            max = cap(rate);
            channels = vec![Vec::new(); ch];
        }
        let n = info.samples_produced.min(pcm.len() / ch.max(1));
        for i in 0..n {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if ch == nch {
                for (c, out) in channels.iter_mut().enumerate() {
                    out.push(pcm[i * ch + c]);
                }
            } else if nch == 1 {
                channels[0].push(0.5 * (pcm[i * 2] + pcm[i * 2 + 1]));
            } else {
                channels[0].push(pcm[i]);
                channels[1].push(pcm[i]);
            }
        }
        if channels[0].len() > max {
            return Err(too_long("MP3"));
        }
    }
    if channels.is_empty() {
        return Err("MP3: no audio frames".into());
    }
    if frames_total > 0 {
        // The length the tag gives, without the encoder's delay and padding.
        let total = (frames_total * spf as u64)
            .saturating_sub(delay as u64)
            .saturating_sub(padding as u64);
        if total > 0 {
            for c in channels.iter_mut() {
                c.truncate(total.min(usize::MAX as u64) as usize);
            }
        }
    }
    finish(rate, channels, nch, 0, "MP3", isrc)
}

// ------------------------------------------------------------------ AIFF

/// An 80-bit IEEE 754 extended float (the AIFF sample rate).
fn extended(b: &[u8]) -> f64 {
    let exp = (u16::from_be_bytes([b[0], b[1]]) & 0x7fff) as i32;
    let mant = u64::from_be_bytes([b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9]]);
    if exp == 0 && mant == 0 {
        return 0.0;
    }
    let v = mant as f64 * 2f64.powi(exp - 16383 - 63);
    if b[0] & 0x80 != 0 {
        -v
    } else {
        v
    }
}

#[derive(Clone, Copy)]
enum AiffSample {
    /// Two's complement, this many bytes, little-endian when true.
    Int(usize, bool),
    /// Unsigned 8 bit ('raw ').
    U8,
    F32,
    F64,
}

struct Comm {
    ch: usize,
    frames: usize,
    bits: usize,
    rate: f64,
    comp: [u8; 4],
}

fn parse_comm(body: &[u8], aifc: bool) -> Result<Comm, String> {
    if body.len() < 18 {
        return Err("broken AIFF format".into());
    }
    let mut comp = *b"NONE";
    if aifc {
        comp.copy_from_slice(body.get(18..22).ok_or("broken AIFF format")?);
    }
    Ok(Comm {
        ch: be16(body, 0).unwrap_or(0) as usize,
        frames: be32(body, 2).unwrap_or(0) as usize,
        bits: be16(body, 6).unwrap_or(0) as usize,
        rate: extended(&body[8..18]),
        comp,
    })
}

fn decode_aiff(d: &[u8]) -> Result<Decoded, String> {
    if d.len() < 12 || &d[0..4] != b"FORM" {
        return Err("not an AIFF file".into());
    }
    let aifc = &d[8..12] == b"AIFC";
    if !aifc && &d[8..12] != b"AIFF" {
        return Err("not an AIFF file".into());
    }
    let mut comm: Option<Comm> = None;
    let mut ssnd: Option<&[u8]> = None;
    let mut isrc = String::new();
    let mut p = 12;
    while p + 8 <= d.len() {
        let id = &d[p..p + 4];
        let size = be32(d, p + 4).unwrap_or(0) as usize;
        let start = p + 8;
        let body = &d[start..start.saturating_add(size).min(d.len())];
        if id == b"COMM" {
            comm = Some(parse_comm(body, aifc)?);
        } else if id == b"SSND" {
            let off = be32(body, 0).ok_or("broken AIFF data")? as usize;
            ssnd = Some(body.get(8usize.saturating_add(off)..).unwrap_or(&[]));
        } else if id == b"ID3 " || id == b"id3 " {
            isrc = id3_isrc(body);
        }
        p = start.saturating_add(size).saturating_add(size & 1);
    }
    let Comm {
        ch,
        frames,
        bits,
        rate,
        comp,
    } = comm.ok_or("AIFF without a format")?;
    let data = ssnd.ok_or("AIFF without data")?;
    if ch == 0 || !(1000.0..=1_536_000.0).contains(&rate) {
        return Err("unsupported AIFF".into());
    }
    let kind = match &comp {
        b"NONE" | b"twos" | b"sowt" if (1..=32).contains(&bits) => {
            AiffSample::Int(bits.div_ceil(8), &comp == b"sowt")
        }
        b"raw " if bits == 8 => AiffSample::U8,
        b"fl32" | b"FL32" => AiffSample::F32,
        b"fl64" | b"FL64" => AiffSample::F64,
        _ => {
            let name: String = comp
                .iter()
                .map(|&b| if b.is_ascii_graphic() { b as char } else { '?' })
                .collect();
            return Err(format!("unsupported AIFC ({})", name.trim()));
        }
    };
    let bytes = match kind {
        AiffSample::Int(n, _) => n,
        AiffSample::U8 => 1,
        AiffSample::F32 => 4,
        AiffSample::F64 => 8,
    };
    let frame = bytes * ch;
    let n = frames.min(data.len() / frame);
    if n > cap(rate.round() as u32) {
        return Err(too_long("AIFF"));
    }
    let keep = ch.min(2);
    let mut channels = vec![Vec::with_capacity(n); keep];
    for f in 0..n {
        for (c, out) in channels.iter_mut().enumerate() {
            let s = &data[f * frame + c * bytes..f * frame + (c + 1) * bytes];
            let v = match kind {
                AiffSample::Int(w, le) => {
                    // Left-justify into an i32, whatever the width.
                    let mut acc = 0u32;
                    for k in 0..w {
                        let b = if le { s[w - 1 - k] } else { s[k] };
                        acc |= (b as u32) << (24 - 8 * k);
                    }
                    acc as i32 as f64 / 2_147_483_648.0
                }
                AiffSample::U8 => (s[0] as f64 - 128.0) / 128.0,
                AiffSample::F32 => f32::from_be_bytes([s[0], s[1], s[2], s[3]]) as f64,
                AiffSample::F64 => {
                    f64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])
                }
            };
            out.push(v as f32);
        }
    }
    let bits = match kind {
        AiffSample::Int(..) | AiffSample::U8 => bits as u32,
        AiffSample::F32 => 32,
        AiffSample::F64 => 64,
    };
    finish(rate.round() as u32, channels, ch, bits, "AIFF", isrc)
}

/// COMM of an AIFF file, walking the chunk headers with seeks.
fn probe_aiff<R: Read + Seek>(r: &mut R) -> Result<Probe, String> {
    let len = r
        .seek(SeekFrom::End(0))
        .map_err(|_| "cannot read the file")?;
    let mut head = [0u8; 12];
    r.seek(SeekFrom::Start(0))
        .map_err(|_| "cannot read the file")?;
    r.read_exact(&mut head).map_err(|_| "not an AIFF file")?;
    let aifc = &head[8..12] == b"AIFC";
    let mut p = 12u64;
    while p + 8 <= len {
        r.seek(SeekFrom::Start(p))
            .map_err(|_| "cannot read the file")?;
        let mut h = [0u8; 8];
        r.read_exact(&mut h).map_err(|_| "cannot read the file")?;
        let size = u32::from_be_bytes([h[4], h[5], h[6], h[7]]) as u64;
        if &h[0..4] == b"COMM" {
            let mut b = vec![0u8; size.min(64) as usize];
            r.read_exact(&mut b).map_err(|_| "broken AIFF format")?;
            let c = parse_comm(&b, aifc)?;
            if c.ch == 0 || !(1000.0..=1_536_000.0).contains(&c.rate) {
                return Err("unsupported AIFF".into());
            }
            let bits = match &c.comp {
                b"fl32" | b"FL32" => 32,
                b"fl64" | b"FL64" => 64,
                _ => c.bits as u32,
            };
            return Ok(Probe {
                rate: c.rate.round() as u32,
                channels: c.ch,
                frames: c.frames as u64,
                bits,
                format: "AIFF",
            });
        }
        p = p + 8 + size + (size & 1);
    }
    Err("AIFF without a format".into())
}

// ------------------------------------------------------------------ entry

fn decode_kind(kind: Kind, bytes: &[u8]) -> Result<Decoded, String> {
    // The decoders are written not to panic; this catches one that does
    // anyway in builds that unwind.
    std::panic::catch_unwind(|| match kind {
        Kind::Wav => decode_wav(&mut Cursor::new(bytes)),
        Kind::Flac => decode_flac(Cursor::new(&bytes[id3_len(bytes)..])),
        Kind::Ogg => decode_ogg(bytes),
        Kind::Mp3 => decode_mp3(bytes),
        Kind::Aiff => decode_aiff(bytes),
    })
    .unwrap_or_else(|_| Err(format!("broken {} file", kind.name())))
}

/// Decode from memory. `ext` is the file extension hint (any case); the
/// content is sniffed first and the hint only breaks ties.
pub fn decode_bytes(bytes: &[u8], ext: &str) -> Result<Decoded, String> {
    if bytes.is_empty() {
        return Err("the file is empty".into());
    }
    let kind = sniff(bytes, ext).ok_or("not a supported audio file")?;
    decode_kind(kind, bytes)
}

fn ext_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Open a file and sniff its kind from the first bytes.
fn open(path: &Path) -> Result<(File, Option<Kind>, String), String> {
    let file = File::open(path).map_err(|_| "cannot open the file".to_string())?;
    let meta = file.metadata().map_err(|_| "cannot read the file")?;
    if meta.is_dir() {
        return Err("not a file".into());
    }
    if meta.len() == 0 {
        return Err("the file is empty".into());
    }
    let ext = ext_of(path);
    let mut head = Vec::new();
    (&file)
        .take(4096)
        .read_to_end(&mut head)
        .map_err(|_| "cannot read the file".to_string())?;
    let kind = sniff(&head, &ext);
    Ok((file, kind, ext))
}

fn decode_native(kind: Kind, file: File) -> Result<Decoded, String> {
    let mut file = file;
    let run = std::panic::AssertUnwindSafe(|| -> Result<Decoded, String> {
        match kind {
            Kind::Wav => {
                file.seek(SeekFrom::Start(0))
                    .map_err(|_| "cannot read the file")?;
                decode_wav(&mut BufReader::with_capacity(1 << 16, &mut file))
            }
            Kind::Flac => {
                let mut head = [0u8; 10];
                file.seek(SeekFrom::Start(0))
                    .map_err(|_| "cannot read the file")?;
                let n = file.read(&mut head).unwrap_or(0);
                let skip = if n == 10 && &head[0..3] == b"ID3" {
                    // The full ID3 length from the header alone.
                    10 + syncsafe(&head[6..10]) + if head[5] & 0x10 != 0 { 10 } else { 0 }
                } else {
                    0
                };
                file.seek(SeekFrom::Start(skip as u64))
                    .map_err(|_| "cannot read the file")?;
                decode_flac(BufReader::with_capacity(1 << 16, &mut file))
            }
            _ => {
                file.seek(SeekFrom::Start(0))
                    .map_err(|_| "cannot read the file")?;
                let mut bytes = Vec::new();
                (&mut file)
                    .take(MAX_READ)
                    .read_to_end(&mut bytes)
                    .map_err(|_| "cannot read the file".to_string())?;
                match kind {
                    Kind::Ogg => decode_ogg(&bytes),
                    Kind::Mp3 => decode_mp3(&bytes),
                    _ => decode_aiff(&bytes),
                }
            }
        }
    });
    std::panic::catch_unwind(run).unwrap_or_else(|_| Err(format!("broken {} file", kind.name())))
}

/// "install ffmpeg for .EXT", kept short for the display.
fn need_ffmpeg(ext: &str) -> String {
    let e: String = ext.chars().take(12).collect();
    format!("install ffmpeg for .{e}")
}

/// Read and decode a file. WAV, FLAC, AIFF, MP3 and Ogg Vorbis natively;
/// an unknown or failing format goes to ffmpeg when it is on PATH (at the
/// file's own rate, see the module notes).
pub fn decode_file(path: &Path) -> Result<Decoded, String> {
    let (file, kind, ext) = open(path)?;
    let mut err = "not a supported audio file".to_string();
    if let Some(kind) = kind {
        match decode_native(kind, file) {
            Ok(d) => return Ok(d),
            Err(e) => err = e,
        }
        // A file that is too long stays too long under ffmpeg.
        if !have_ffmpeg() || err.contains("longer than") {
            return Err(err);
        }
    } else if !have_ffmpeg() {
        return Err(if FFMPEG_EXTS.contains(&ext.as_str()) {
            need_ffmpeg(&ext)
        } else {
            err
        });
    }
    // Keep the native decoder's message when ffmpeg fails too.
    ffmpeg_decode(path).map_err(|e| if kind.is_some() { err } else { e })
}

/// Rate, channels, length and bit depth without decoding: headers only
/// for WAV, FLAC and AIFF; the last Ogg page for Ogg Vorbis; the Xing/Info
/// frame for MP3 (a full decode when there is none); ffprobe otherwise.
pub fn probe(path: &Path) -> Result<Probe, String> {
    let (mut file, kind, ext) = open(path)?;
    file.seek(SeekFrom::Start(0))
        .map_err(|_| "cannot read the file")?;
    let mut r = BufReader::with_capacity(1 << 16, file);
    let native: Result<Probe, String> = match kind {
        Some(Kind::Wav) => wav::scan(&mut r).map(|s| Probe {
            rate: s.info.rate,
            channels: s.info.channels as usize,
            frames: s.info.frames,
            bits: s.info.bits as u32,
            format: wav_name(&s),
        }),
        Some(Kind::Flac) => {
            let mut head = [0u8; 10];
            let n = r.read(&mut head).unwrap_or(0);
            let skip = if n == 10 && &head[0..3] == b"ID3" {
                10 + syncsafe(&head[6..10])
            } else {
                0
            };
            let _ = r.seek(SeekFrom::Start(skip as u64));
            match claxon::FlacReader::new(&mut r) {
                Ok(f) => {
                    let si = f.streaminfo();
                    match si.samples {
                        Some(n) if n > 0 => Ok(Probe {
                            rate: si.sample_rate,
                            channels: si.channels as usize,
                            frames: n,
                            bits: si.bits_per_sample,
                            format: "FLAC",
                        }),
                        // Unknown length in STREAMINFO: decode to count.
                        _ => decode_file(path).map(|d| probe_of(&d)),
                    }
                }
                Err(_) => Err("broken FLAC file".into()),
            }
        }
        Some(Kind::Aiff) => probe_aiff(&mut r),
        Some(Kind::Ogg) => {
            let granule = ogg_last_granule(&mut r);
            let _ = r.seek(SeekFrom::Start(0));
            match lewton::inside_ogg::OggStreamReader::new(&mut r) {
                Ok(o) => match granule {
                    Some(g) if g > 0 => Ok(Probe {
                        rate: o.ident_hdr.audio_sample_rate,
                        channels: o.ident_hdr.audio_channels as usize,
                        frames: g,
                        bits: 0,
                        format: "Ogg Vorbis",
                    }),
                    _ => decode_file(path).map(|d| probe_of(&d)),
                },
                Err(_) => Err("broken Ogg Vorbis file".into()),
            }
        }
        Some(Kind::Mp3) => {
            let mut head = Vec::new();
            let _ = (&mut r).take(1 << 20).read_to_end(&mut head);
            let (_, h, x) = mp3_start(&head);
            match (h, x) {
                (Some(h), Some((frames, delay, pad))) if frames > 0 => {
                    let spf = if h.mpeg1 { 1152 } else { 576 };
                    let ch = if h.mono { 1 } else { 2 };
                    Ok(Probe {
                        rate: h.rate,
                        channels: ch,
                        frames: (frames * spf).saturating_sub((delay + pad) as u64),
                        bits: 0,
                        format: "MP3",
                    })
                }
                _ => decode_file(path).map(|d| probe_of(&d)),
            }
        }
        None => Err("not a supported audio file".into()),
    };
    match native {
        Ok(p) => Ok(p),
        Err(e) if have_ffmpeg() => ffprobe_full(&ffmpeg_input(path))
            .map(|f| Probe {
                rate: f.rate,
                channels: f.channels,
                frames: f.frames,
                bits: f.bits,
                format: "ffmpeg",
            })
            .ok_or(e),
        Err(e) => Err(if kind.is_none() && FFMPEG_EXTS.contains(&ext.as_str()) {
            need_ffmpeg(&ext)
        } else {
            e
        }),
    }
}

fn probe_of(d: &Decoded) -> Probe {
    Probe {
        rate: d.rate,
        channels: d.file_channels,
        frames: d.channels.first().map(|c| c.len()).unwrap_or(0) as u64,
        bits: d.bits,
        format: d.format,
    }
}

// ------------------------------------------------------------------ ffmpeg

/// The path as an ffmpeg input or output that cannot be taken for an
/// option or a network protocol.
pub(crate) fn ffmpeg_input(path: &Path) -> OsString {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|d| d.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    });
    let mut s = OsString::from("file:");
    s.push(abs.as_os_str());
    s
}

struct FfProbe {
    rate: u32,
    channels: usize,
    bits: u32,
    frames: u64,
    isrc: String,
}

/// Rate, channels, bit depth, length and ISRC of the first audio stream.
fn ffprobe_full(input: &OsString) -> Option<FfProbe> {
    let mut cmd = Command::new("ffprobe");
    cmd.args([
        "-v",
        "error",
        "-select_streams",
        "a:0",
        "-show_entries",
        "stream=sample_rate,channels,bits_per_raw_sample,bits_per_sample,duration:stream_tags:format=duration:format_tags",
        "-of",
        "default=noprint_wrappers=1",
    ])
    .arg(input);
    let out = run_tool(cmd, 1 << 20, PROBE_TIMEOUT).ok()?;
    if !out.ok {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (mut rate, mut ch, mut bits, mut dur) = (None, None, 0u32, None::<f64>);
    let mut isrc = String::new();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim();
        match k {
            "sample_rate" => rate = v.parse::<u32>().ok(),
            "channels" => ch = v.parse::<usize>().ok(),
            "bits_per_raw_sample" | "bits_per_sample" => {
                bits = bits.max(v.parse::<u32>().unwrap_or(0))
            }
            "duration" => {
                if let Ok(d) = v.parse::<f64>() {
                    dur = Some(dur.map_or(d, |x: f64| x.max(d)));
                }
            }
            _ => {
                let key = k.strip_prefix("TAG:").unwrap_or("");
                if isrc.is_empty()
                    && (key.eq_ignore_ascii_case("isrc") || key.eq_ignore_ascii_case("tsrc"))
                {
                    isrc = wav::normalize_isrc(v).unwrap_or_default();
                }
            }
        }
    }
    match (rate, ch) {
        (Some(r), Some(c)) if (8000..=768_000).contains(&r) && c > 0 => Some(FfProbe {
            rate: r,
            channels: c,
            bits,
            frames: dur.map(|d| (d * r as f64).round() as u64).unwrap_or(0),
            isrc,
        }),
        _ => None,
    }
}

/// Decode any format ffmpeg reads into f32 at its own rate (1 or 2
/// channels).
pub(crate) fn ffmpeg_decode(path: &Path) -> Result<Decoded, String> {
    let input = ffmpeg_input(path);
    let p = ffprobe_full(&input);
    let (rate, file_channels, isrc) = match &p {
        Some(p) => (p.rate, p.channels, p.isrc.clone()),
        None => (FFMPEG_RATE, 2, String::new()),
    };
    let out_ch = file_channels.min(2);
    let d = ffmpeg_pcm(&input, rate, out_ch)?;
    // ffmpeg's bit depth for lossless sources (FLAC, ALAC, WavPack, PCM).
    let bits = p.map(|p| p.bits).unwrap_or(0);
    finish(rate, d, file_channels, bits, "ffmpeg", isrc)
}

/// Run ffmpeg to f32le at `rate` with `out_ch` channels.
pub(crate) fn ffmpeg_pcm(
    input: &OsString,
    rate: u32,
    out_ch: usize,
) -> Result<Vec<Vec<f32>>, String> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-nostdin", "-i"])
        .arg(input)
        .args(["-vn", "-map", "0:a:0", "-f", "f32le", "-ac"])
        .arg(out_ch.to_string())
        .arg("-ar")
        .arg(rate.to_string())
        .arg("-");
    // One frame more than the cap tells "too long" from "exactly 6 hours".
    let max = ((cap(rate) as u64) + 1).saturating_mul(out_ch as u64 * 4);
    let out = run_tool(cmd, max, FFMPEG_TIMEOUT)?;
    let frame = out_ch * 4;
    let n = out.stdout.len() / frame;
    if out.cut {
        return Err(too_long("ffmpeg"));
    }
    if !out.ok && n == 0 {
        return Err("ffmpeg could not read it".into());
    }
    let mut channels = vec![Vec::with_capacity(n); out_ch];
    for f in 0..n {
        for (c, ch) in channels.iter_mut().enumerate() {
            let at = f * frame + c * 4;
            let b = &out.stdout[at..at + 4];
            ch.push(f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        }
    }
    Ok(channels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wav::{SampleFormat, WavMeta};
    use std::path::PathBuf;
    use std::process::Stdio;

    fn sine(n: usize, rate: f32, hz: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 / rate * hz * std::f32::consts::TAU).sin() * amp)
            .collect()
    }

    fn grid(x: &[f32], bits: u32) -> Vec<f32> {
        let full = (1u32 << (bits - 1)) as f32;
        x.iter().map(|v| (v * full).round() / full).collect()
    }

    /// The frequency from rising zero crossings (linearly interpolated)
    /// between the first and the last one, skipping the edges.
    fn pitch(x: &[f32], rate: u32) -> f64 {
        let x = &x[x.len() / 10..x.len() * 9 / 10];
        let mut cross = Vec::new();
        for i in 1..x.len() {
            if x[i - 1] < 0.0 && x[i] >= 0.0 {
                let t = (i - 1) as f64 + (-x[i - 1] / (x[i] - x[i - 1])) as f64;
                cross.push(t);
            }
        }
        assert!(cross.len() > 10, "no tone");
        (cross.len() - 1) as f64 / ((cross[cross.len() - 1] - cross[0]) / rate as f64)
    }

    fn close(a: &[f32], b: &[f32], tol: f32) {
        assert_eq!(a.len(), b.len());
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            assert!((x - y).abs() <= tol, "{i}: {x} vs {y}");
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nirumasterlab-decode-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Run ffmpeg quietly; false when it is missing or fails.
    fn ffmpeg(args: &[&std::ffi::OsStr]) -> bool {
        have_ffmpeg()
            && Command::new("ffmpeg")
                .args(["-v", "error", "-nostdin", "-y"])
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
    }

    // ------------------------------------------------------ WAV builders

    /// A WAV in memory with any format tag, bits, extensible or not, and
    /// an optional RF64 header.
    fn wav_bytes(
        rate: u32,
        tag: u16,
        bits: u16,
        valid: u16,
        ext: bool,
        rf64: bool,
        chans: &[Vec<f32>],
    ) -> Vec<u8> {
        let ch = chans.len() as u16;
        let bytes = bits as usize / 8;
        let mut data = Vec::new();
        for f in 0..chans[0].len() {
            for c in chans {
                let v = c[f] as f64;
                match (tag, bits) {
                    (3, 32) => data.extend_from_slice(&(v as f32).to_le_bytes()),
                    (3, 64) => data.extend_from_slice(&v.to_le_bytes()),
                    (1, 8) => data.push(((v * 128.0).round() + 128.0).clamp(0.0, 255.0) as u8),
                    _ => {
                        let full = 2f64.powi(bits as i32 - 1);
                        let i = (v * full).round().clamp(-full, full - 1.0) as i64;
                        data.extend_from_slice(&i.to_le_bytes()[..bytes]);
                    }
                }
            }
        }
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&(if ext { 0xfffe } else { tag }).to_le_bytes());
        fmt.extend_from_slice(&ch.to_le_bytes());
        fmt.extend_from_slice(&rate.to_le_bytes());
        fmt.extend_from_slice(&(rate * ch as u32 * bytes as u32).to_le_bytes());
        fmt.extend_from_slice(&(ch * bytes as u16).to_le_bytes());
        fmt.extend_from_slice(&bits.to_le_bytes());
        if ext {
            fmt.extend_from_slice(&22u16.to_le_bytes());
            fmt.extend_from_slice(&valid.to_le_bytes());
            fmt.extend_from_slice(&3u32.to_le_bytes());
            fmt.extend_from_slice(&tag.to_le_bytes());
            fmt.extend_from_slice(&[0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]);
        }
        let mut body = b"WAVE".to_vec();
        if rf64 {
            body.extend_from_slice(b"ds64");
            body.extend_from_slice(&28u32.to_le_bytes());
            let riff = 4 + 36 + 8 + fmt.len() + 8 + 3 + 1 + 8 + data.len() + (data.len() & 1);
            body.extend_from_slice(&(riff as u64).to_le_bytes());
            body.extend_from_slice(&(data.len() as u64).to_le_bytes());
            body.extend_from_slice(&(chans[0].len() as u64).to_le_bytes());
            body.extend_from_slice(&0u32.to_le_bytes());
        }
        body.extend_from_slice(b"fmt ");
        body.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
        body.extend_from_slice(&fmt);
        // An odd-sized unknown chunk with its pad byte.
        body.extend_from_slice(b"odd \x03\0\0\0abc\0");
        body.extend_from_slice(b"data");
        body.extend_from_slice(&(if rf64 { u32::MAX } else { data.len() as u32 }).to_le_bytes());
        body.extend_from_slice(&data);
        if data.len() % 2 == 1 {
            body.push(0);
        }
        let mut out = if rf64 {
            b"RF64".to_vec()
        } else {
            b"RIFF".to_vec()
        };
        out.extend_from_slice(&(if rf64 { u32::MAX } else { body.len() as u32 }).to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn wav_formats() {
        let l = sine(1001, 44100.0, 440.0, 0.8);
        let r = sine(1001, 44100.0, 660.0, 0.4);
        let st = [l.clone(), r.clone()];
        for (tag, bits, valid, ext, tol) in [
            (1u16, 16u16, 16u16, false, 1e-4f32),
            (1, 24, 24, false, 1e-6),
            (1, 32, 32, false, 1e-7),
            (3, 32, 32, false, 0.0),
            (3, 64, 64, false, 1e-7),
            (1, 8, 8, false, 1e-2),
            (1, 24, 24, true, 1e-6),
            (1, 32, 24, true, 1e-6),
            (3, 32, 32, true, 0.0),
        ] {
            for rf64 in [false, true] {
                let bytes = wav_bytes(44100, tag, bits, valid, ext, rf64, &st);
                let d = decode_bytes(&bytes, "wav").unwrap();
                assert_eq!(
                    (d.rate, d.file_channels, d.bits),
                    (44100, 2, valid as u32),
                    "{tag} {bits} {ext} {rf64}"
                );
                assert_eq!(d.format, if rf64 { "RF64" } else { "WAV" });
                close(&d.channels[0], &l, tol);
                close(&d.channels[1], &r, tol);
                let info = wav::read_info_bytes(&bytes).unwrap();
                assert_eq!(info.frames, 1001);
                assert_eq!(info.rf64, rf64);
            }
        }
        // Mono 24-bit with an odd data size, and more than two channels.
        let mono = wav_bytes(48000, 1, 24, 24, false, false, std::slice::from_ref(&l));
        let d = decode_bytes(&mono, "").unwrap();
        assert_eq!((d.channels.len(), d.channels[0].len()), (1, 1001));
        let six: Vec<Vec<f32>> = (0..6).map(|_| l.clone()).collect();
        let d = decode_bytes(&wav_bytes(48000, 1, 16, 16, true, false, &six), "").unwrap();
        assert_eq!((d.channels.len(), d.file_channels), (2, 6));
        // Truncated data: what is there.
        let d = decode_bytes(&mono[..mono.len() - 300], "").unwrap();
        assert_eq!(d.channels[0].len(), 1001 - 100);
        assert!(decode_bytes(b"RIFF....WAVEjunk", "wav").is_err());
        assert!(decode_bytes(&wav_bytes(44100, 1, 12, 12, false, false, &st), "wav").is_err());
    }

    #[test]
    fn isrc_and_rf64_from_our_writer() {
        let d = dir("bwf");
        let l = grid(&sine(4410, 44100.0, 440.0, 0.5), 24);
        let p = d.join("bwf.wav");
        let meta = WavMeta {
            title: "Tone".into(),
            isrc: "SE-ABC-26-00042".into(),
            ..WavMeta::default()
        };
        wav::write_file(&p, 44100, &[&l, &l], SampleFormat::Int24, &meta).unwrap();
        let dec = decode_file(&p).unwrap();
        assert_eq!(
            (dec.isrc.as_str(), dec.bits, dec.format),
            ("SEABC2600042", 24, "WAV")
        );
        assert_eq!(dec.channels[0], l);
        // The RF64 form of the same file.
        let q = d.join("rf.wav");
        let mut w = wav::WavWriter::create_ext(&q, 44100, 2, SampleFormat::Int24, Some(&meta), 100)
            .unwrap();
        w.write(&[&l, &l]).unwrap();
        w.finish().unwrap();
        let dec = decode_file(&q).unwrap();
        assert_eq!((dec.isrc.as_str(), dec.format), ("SEABC2600042", "RF64"));
        assert_eq!(dec.channels[1], l);
        std::fs::remove_dir_all(&d).unwrap();
    }

    // ------------------------------------------------------ FLAC writer
    //
    // A tiny FLAC encoder: STREAMINFO, an optional Vorbis comment, then
    // fixed-size frames with VERBATIM subframes, a CRC-8 on each frame
    // header and a CRC-16 on each frame.

    struct Bits {
        out: Vec<u8>,
        acc: u8,
        n: u32,
    }

    impl Bits {
        fn put(&mut self, v: u64, bits: u32) {
            for i in (0..bits).rev() {
                self.acc = self.acc << 1 | ((v >> i) & 1) as u8;
                self.n += 1;
                if self.n == 8 {
                    self.out.push(self.acc);
                    self.acc = 0;
                    self.n = 0;
                }
            }
        }
    }

    fn crc8(d: &[u8]) -> u8 {
        let mut c = 0u8;
        for &b in d {
            c ^= b;
            for _ in 0..8 {
                c = if c & 0x80 != 0 { c << 1 ^ 0x07 } else { c << 1 };
            }
        }
        c
    }

    fn crc16(d: &[u8]) -> u16 {
        let mut c = 0u16;
        for &b in d {
            c ^= (b as u16) << 8;
            for _ in 0..8 {
                c = if c & 0x8000 != 0 {
                    c << 1 ^ 0x8005
                } else {
                    c << 1
                };
            }
        }
        c
    }

    fn flac(rate: u32, bits: u32, channels: &[Vec<f32>], block: usize, isrc: &str) -> Vec<u8> {
        let nch = channels.len();
        let frames = channels[0].len();
        let full = (1i64 << (bits - 1)) as f64;
        let mut out = b"fLaC".to_vec();
        let mut si = Bits {
            out: Vec::new(),
            acc: 0,
            n: 0,
        };
        si.put(block as u64, 16);
        si.put(block as u64, 16);
        si.put(0, 24);
        si.put(0, 24);
        si.put(rate as u64, 20);
        si.put(nch as u64 - 1, 3);
        si.put(bits as u64 - 1, 5);
        si.put(frames as u64, 36);
        si.put(0, 64);
        si.put(0, 64);
        let last = if isrc.is_empty() { 0x80 } else { 0 };
        out.push(last);
        out.extend_from_slice(&34u32.to_be_bytes()[1..]);
        out.extend_from_slice(&si.out);
        if !isrc.is_empty() {
            let mut vc = Vec::new();
            vc.extend_from_slice(&4u32.to_le_bytes());
            vc.extend_from_slice(b"test");
            vc.extend_from_slice(&1u32.to_le_bytes());
            let c = format!("ISRC={isrc}");
            vc.extend_from_slice(&(c.len() as u32).to_le_bytes());
            vc.extend_from_slice(c.as_bytes());
            out.push(0x84);
            out.extend_from_slice(&(vc.len() as u32).to_be_bytes()[1..]);
            out.extend_from_slice(&vc);
        }
        let size_code = if bits == 16 { 0b100 } else { 0b110 };
        let mut at = 0;
        let mut num = 0u8;
        while at < frames {
            let bs = block.min(frames - at);
            let mut hdr = vec![
                0xff,
                0xf8,
                0b0111_0000,
                ((nch as u8 - 1) << 4) | (size_code << 1),
            ];
            hdr.push(num);
            hdr.extend_from_slice(&((bs - 1) as u16).to_be_bytes());
            hdr.push(crc8(&hdr));
            let mut b = Bits {
                out: hdr,
                acc: 0,
                n: 0,
            };
            for c in channels {
                b.put(0b0000_0010, 8); // VERBATIM, no wasted bits
                for &v in &c[at..at + bs] {
                    let i =
                        ((v as f64 * full).round() as i64).clamp(-(full as i64), full as i64 - 1);
                    b.put(i as u64 & ((1u64 << bits) - 1), bits);
                }
            }
            while b.n != 0 {
                b.put(0, 1);
            }
            let crc = crc16(&b.out);
            b.out.extend_from_slice(&crc.to_be_bytes());
            out.extend_from_slice(&b.out);
            at += bs;
            num += 1;
        }
        out
    }

    #[test]
    fn flac_native() {
        let l = sine(3000, 48000.0, 440.0, 0.9);
        let r = sine(3000, 48000.0, 1000.0, 0.5);
        for bits in [16, 24] {
            for chans in [vec![l.clone()], vec![l.clone(), r.clone()]] {
                let bytes = flac(48000, bits, &chans, 1024, "SE-ABC-26-00007");
                let d = decode_bytes(&bytes, "").unwrap();
                assert_eq!((d.rate, d.format, d.bits), (48000, "FLAC", bits));
                assert_eq!(d.isrc, "SEABC2600007");
                assert_eq!(d.file_channels, chans.len());
                for (a, b) in d.channels.iter().zip(&chans) {
                    close(a, b, 1e-4);
                }
                // Truncated in the third frame: the first two remain.
                let d = decode_bytes(&bytes[..bytes.len() - 200], "flac").unwrap();
                assert_eq!(d.channels[0].len(), 2048);
            }
        }
        let good = flac(48000, 16, std::slice::from_ref(&l), 1024, "");
        assert!(decode_bytes(b"fLaC\x80\x00\x00\x02xx", "flac").is_err());
        assert!(decode_bytes(&good[..50], "flac").is_err());
        // From a file, behind an ID3v2 tag, and probed.
        let dd = dir("flac");
        let p = dd.join("a.flac");
        let mut tagged = b"ID3\x03\x00\x00\x00\x00\x00\x0aTAGGEDDATA".to_vec();
        tagged.extend_from_slice(&good);
        std::fs::write(&p, &tagged).unwrap();
        let d = decode_file(&p).unwrap();
        assert_eq!((d.format, d.channels[0].len()), ("FLAC", 3000));
        let pr = probe(&p).unwrap();
        assert_eq!(
            pr,
            Probe {
                rate: 48000,
                channels: 1,
                frames: 3000,
                bits: 16,
                format: "FLAC"
            }
        );
        std::fs::remove_dir_all(&dd).unwrap();
    }

    #[test]
    fn flac_from_ffmpeg() {
        let d = dir("flacff");
        let w = d.join("src.wav");
        let l = grid(&sine(44100, 44100.0, 440.0, 0.7), 24);
        let r = grid(&sine(44100, 44100.0, 660.0, 0.3), 24);
        wav::write_file(
            &w,
            44100,
            &[&l, &r],
            SampleFormat::Int24,
            &WavMeta::default(),
        )
        .unwrap();
        let f = d.join("ff.flac");
        if !ffmpeg(&[
            "-i".as_ref(),
            w.as_os_str(),
            "-c:a".as_ref(),
            "flac".as_ref(),
            "-metadata".as_ref(),
            "ISRC=GBAYE6700012".as_ref(),
            f.as_os_str(),
        ]) {
            eprintln!("note: ffmpeg with FLAC not available, skipping");
            std::fs::remove_dir_all(&d).unwrap();
            return;
        }
        let dec = decode_file(&f).unwrap();
        assert_eq!((dec.format, dec.bits, dec.rate), ("FLAC", 24, 44100));
        assert_eq!(dec.isrc, "GBAYE6700012");
        assert_eq!(dec.channels[0], l, "lossless");
        assert_eq!(dec.channels[1], r);
        let t = std::time::Instant::now();
        let p = probe(&f).unwrap();
        assert!(t.elapsed() < Duration::from_millis(200));
        assert_eq!((p.frames, p.channels, p.bits), (44100, 2, 24));
        std::fs::remove_dir_all(&d).unwrap();
    }

    // ------------------------------------------------------ AIFF writer

    fn ext80(rate: u32) -> [u8; 10] {
        let m = rate as u64;
        let lz = m.leading_zeros();
        let exp = (16383 + 63 - lz) as u16;
        let mut out = [0u8; 10];
        out[..2].copy_from_slice(&exp.to_be_bytes());
        out[2..].copy_from_slice(&(m << lz).to_be_bytes());
        out
    }

    fn aiff(rate: u32, bits: u16, comp: Option<&[u8; 4]>, channels: &[Vec<f32>]) -> Vec<u8> {
        let ch = channels.len();
        let frames = channels[0].len();
        let mut data = Vec::new();
        for f in 0..frames {
            for c in channels {
                let v = c[f] as f64;
                match comp {
                    Some(b"fl32") => data.extend_from_slice(&(v as f32).to_be_bytes()),
                    _ => {
                        let full = (1i64 << (bits - 1)) as f64;
                        let i = ((v * full).round() as i64).clamp(-(full as i64), full as i64 - 1);
                        let bytes = i.to_be_bytes();
                        let n = bits as usize / 8;
                        let mut s = bytes[8 - n..].to_vec();
                        if comp == Some(b"sowt") {
                            s.reverse();
                        }
                        data.extend_from_slice(&s);
                    }
                }
            }
        }
        let mut comm = Vec::new();
        comm.extend_from_slice(&(ch as u16).to_be_bytes());
        comm.extend_from_slice(&(frames as u32).to_be_bytes());
        comm.extend_from_slice(&bits.to_be_bytes());
        comm.extend_from_slice(&ext80(rate));
        if let Some(c) = comp {
            comm.extend_from_slice(c);
            comm.extend_from_slice(b"\x00\x00"); // empty name, padded
        }
        let mut body = Vec::new();
        body.extend_from_slice(if comp.is_some() { b"AIFC" } else { b"AIFF" });
        body.extend_from_slice(b"COMM");
        body.extend_from_slice(&(comm.len() as u32).to_be_bytes());
        body.extend_from_slice(&comm);
        body.extend_from_slice(b"SSND");
        body.extend_from_slice(&(data.len() as u32 + 8).to_be_bytes());
        body.extend_from_slice(&[0; 8]);
        body.extend_from_slice(&data);
        if data.len() % 2 == 1 {
            body.push(0);
        }
        let mut out = b"FORM".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn aiff_and_aifc() {
        let l = sine(1001, 44100.0, 440.0, 0.9);
        let r = sine(1001, 44100.0, 660.0, 0.3);
        let st = [l.clone(), r.clone()];
        for (bits, comp, tol, want_bits) in [
            (16, None, 1e-4, 16),
            (24, None, 1e-6, 24),
            (32, None, 1e-7, 32),
            (16, Some(b"sowt"), 1e-4, 16),
            (24, Some(b"NONE"), 1e-6, 24),
            (32, Some(b"fl32"), 0.0, 32),
        ] {
            let bytes = aiff(44100, bits, comp, &st);
            let d = decode_bytes(&bytes, "aif").unwrap();
            assert_eq!(
                (d.rate, d.file_channels, d.format, d.bits),
                (44100, 2, "AIFF", want_bits)
            );
            close(&d.channels[0], &l, tol);
            close(&d.channels[1], &r, tol);
        }
        let mono = aiff(22050, 24, None, std::slice::from_ref(&l));
        let d = decode_bytes(&mono, "").unwrap();
        assert_eq!(
            (d.rate, d.channels.len(), d.channels[0].len()),
            (22050, 1, 1001)
        );
        assert_eq!(extended(&ext80(96000)), 96000.0);
        let odd = aiff(44100, 16, Some(b"ulaw"), &st);
        assert!(decode_bytes(&odd, "aifc").is_err());
        let dd = dir("aiff");
        let p = dd.join("a.aiff");
        std::fs::write(&p, &mono).unwrap();
        assert_eq!(
            probe(&p).unwrap(),
            Probe {
                rate: 22050,
                channels: 1,
                frames: 1001,
                bits: 24,
                format: "AIFF"
            }
        );
        std::fs::remove_dir_all(&dd).unwrap();
    }

    #[test]
    fn id3_parsing() {
        // v2.3 with a Latin-1 TIT2 and a UTF-16 TSRC.
        let mut frames = Vec::new();
        let mut put = |id: &[u8], body: &[u8]| {
            frames.extend_from_slice(id);
            frames.extend_from_slice(&(body.len() as u32).to_be_bytes());
            frames.extend_from_slice(&[0, 0]);
            frames.extend_from_slice(body);
        };
        put(b"TIT2", b"\x00Hall\xe5");
        let mut tsrc = vec![1u8, 0xff, 0xfe];
        for u in "SE-ABC-26-00009".encode_utf16() {
            tsrc.extend_from_slice(&u.to_le_bytes());
        }
        put(b"TSRC", &tsrc);
        let mut tag = b"ID3\x03\x00\x00".to_vec();
        let n = frames.len() + 20;
        tag.extend_from_slice(&[
            (n >> 21) as u8 & 0x7f,
            (n >> 14) as u8 & 0x7f,
            (n >> 7) as u8 & 0x7f,
            n as u8 & 0x7f,
        ]);
        tag.extend_from_slice(&frames);
        tag.extend_from_slice(&[0u8; 20]);
        let f = id3_frames(&tag);
        assert_eq!(f.len(), 2);
        assert_eq!(id3_text(&f[0].1), "Hallå");
        assert_eq!(id3_isrc(&tag), "SEABC2600009");
        assert!(id3_frames(b"ID3").is_empty());
    }

    #[test]
    fn mp3_and_ogg_from_ffmpeg() {
        let d = dir("lossy");
        let w = d.join("src.wav");
        let l = sine(48000, 48000.0, 440.0, 0.5);
        let r = sine(48000, 48000.0, 660.0, 0.25);
        wav::write_file(
            &w,
            48000,
            &[&l, &r],
            SampleFormat::Int16,
            &WavMeta::default(),
        )
        .unwrap();
        let m = d.join("t.mp3");
        if !ffmpeg(&[
            "-i".as_ref(),
            w.as_os_str(),
            "-c:a".as_ref(),
            "libmp3lame".as_ref(),
            "-b:a".as_ref(),
            "192k".as_ref(),
            "-id3v2_version".as_ref(),
            "3".as_ref(),
            "-metadata".as_ref(),
            "TSRC=SE-ABC-26-00003".as_ref(),
            m.as_os_str(),
        ]) {
            eprintln!("note: ffmpeg with libmp3lame not available, skipping MP3");
        } else {
            let dec = decode_file(&m).unwrap();
            assert_eq!((dec.format, dec.rate, dec.bits), ("MP3", 48000, 0));
            assert_eq!(dec.isrc, "SEABC2600003");
            // The LAME tag gives the exact length.
            assert_eq!(dec.channels[0].len(), 48000);
            assert!((pitch(&dec.channels[0], 48000) / 440.0 - 1.0).abs() < 0.005);
            assert!((pitch(&dec.channels[1], 48000) / 660.0 - 1.0).abs() < 0.005);
            let p = probe(&m).unwrap();
            assert_eq!((p.frames, p.channels, p.rate), (48000, 2, 48000));
        }
        let o = d.join("t.ogg");
        if !ffmpeg(&[
            "-i".as_ref(),
            w.as_os_str(),
            "-c:a".as_ref(),
            "libvorbis".as_ref(),
            "-metadata".as_ref(),
            "ISRC=SEABC2600004".as_ref(),
            o.as_os_str(),
        ]) {
            eprintln!("note: ffmpeg with libvorbis not available, skipping Ogg");
        } else {
            let dec = decode_file(&o).unwrap();
            assert_eq!((dec.format, dec.rate), ("Ogg Vorbis", 48000));
            assert_eq!(dec.isrc, "SEABC2600004");
            assert_eq!(dec.channels[0].len(), 48000);
            assert!((pitch(&dec.channels[0], 48000) / 440.0 - 1.0).abs() < 0.005);
            let p = probe(&o).unwrap();
            assert!((p.frames as i64 - 48000).abs() < 100, "{}", p.frames);
        }
        // Something only ffmpeg reads.
        let mka = d.join("-tone.mka");
        if ffmpeg(&[
            "-i".as_ref(),
            w.as_os_str(),
            "-c:a".as_ref(),
            "pcm_s24le".as_ref(),
            mka.as_os_str(),
        ]) {
            let dec = decode_file(&mka).unwrap();
            assert_eq!(
                (dec.format, dec.rate, dec.file_channels),
                ("ffmpeg", 48000, 2)
            );
            assert_eq!(dec.bits, 24);
            assert!((dec.channels[0].len() as i64 - 48000).abs() < 10);
            let p = probe(&mka).unwrap();
            assert_eq!((p.format, p.rate, p.channels), ("ffmpeg", 48000, 2));
            assert!((p.frames as i64 - 48000).abs() < 100);
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn probe_is_fast_and_right() {
        let d = dir("probe");
        let l = vec![0.25f32; 480_000];
        let p = d.join("ten.wav");
        wav::write_file(
            &p,
            48000,
            &[&l, &l],
            SampleFormat::Float32,
            &WavMeta::default(),
        )
        .unwrap();
        let t = std::time::Instant::now();
        let pr = probe(&p).unwrap();
        assert!(t.elapsed() < Duration::from_millis(50));
        assert_eq!(
            pr,
            Probe {
                rate: 48000,
                channels: 2,
                frames: 480_000,
                bits: 32,
                format: "WAV"
            }
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn hostile_input_and_errors() {
        let mut junk = Vec::new();
        let mut x = 0x1234_5678u32;
        for _ in 0..5000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            junk.push(x as u8);
        }
        let l = sine(500, 44100.0, 440.0, 0.5);
        let samples: Vec<Vec<u8>> = vec![
            wav_bytes(44100, 1, 16, 16, false, false, std::slice::from_ref(&l)),
            wav_bytes(44100, 1, 16, 16, false, true, std::slice::from_ref(&l)),
            flac(44100, 16, std::slice::from_ref(&l), 256, ""),
            aiff(44100, 16, None, std::slice::from_ref(&l)),
        ];
        for ext in ["wav", "flac", "ogg", "mp3", "aiff", "", "xyz"] {
            assert!(decode_bytes(&[], ext).is_err());
            assert!(decode_bytes(&junk, ext).is_err(), "{ext}");
            assert!(decode_bytes(b"\xff", ext).is_err());
        }
        for good in &samples {
            let magic = &good[..4];
            for n in [4, 8, 12, 16, 20, 30, 40, 44] {
                assert!(decode_bytes(&good[..n], "").is_err(), "{magic:?} {n}");
            }
            let mut g = good[..12].to_vec();
            g.extend_from_slice(&junk);
            assert!(decode_bytes(&g, "").is_err(), "{magic:?} junk");
            for n in (0..good.len()).step_by(37) {
                let _ = decode_bytes(&good[..n], "");
            }
            let mut m = good.clone();
            let mid = m.len() / 3;
            let end = (mid + 300).min(m.len());
            m[mid..end].copy_from_slice(&junk[..end - mid]);
            let _ = decode_bytes(&m, "");
        }
        let dd = dir("err");
        let junkf = dd.join("noise.m4a");
        std::fs::write(&junkf, [7u8; 300]).unwrap();
        let e = decode_file(&junkf).err().unwrap();
        if !have_ffmpeg() {
            assert_eq!(e, "install ffmpeg for .m4a");
        }
        assert!(decode_file(&dd.join("missing.wav")).is_err());
        assert!(decode_file(&dd).is_err());
        let empty = dd.join("empty.wav");
        std::fs::write(&empty, []).unwrap();
        assert_eq!(
            decode_file(&empty).err().as_deref(),
            Some("the file is empty")
        );
        std::fs::remove_dir_all(&dd).unwrap();
    }
}

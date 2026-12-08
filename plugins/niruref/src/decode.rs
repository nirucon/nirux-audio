//! Copied from plugins/nirusample/src/decode.rs (NIRUSAMPLE), with WAV
//! through the kit's `niruaudio::wav`; NIRUREF decodes reference tracks.
//!
//! Audio file decoding.
//!
//! WAV goes through `niruaudio::wav`. FLAC is decoded with `claxon`
//! (Apache-2.0), Ogg Vorbis with `lewton` (MIT or Apache-2.0) and its `ogg`
//! container reader (BSD-3-Clause, with `byteorder`, Unlicense or MIT, and
//! `tinyvec`, Zlib or Apache-2.0 or MIT), MP3 with `nanomp3` (MIT or
//! Apache-2.0, a Rust port of minimp3, CC0). AIFF and AIFC are read here.
//! Everything else is handed to `ffmpeg` when it is on PATH.
//!
//! The content decides the format (RIFF/WAVE, fLaC, OggS, FORM/AIFF or
//! AIFC, an ID3v2 tag or an MPEG frame header); the file extension is only
//! used when the content says nothing. Long files are cut at `max_frames`,
//! broken or truncated ones give what decoded before the damage, or an
//! error short enough for the one-line display.
//!
//! ffmpeg runs at the file's own rate: `ffprobe` asks for the rate and the
//! channel count of the first audio stream, and ffmpeg is told to keep
//! them (`-ar RATE -ac 1|2`). Without ffprobe, or when it gives nothing
//! usable, ffmpeg resamples to 48 kHz stereo. Both run with a timeout and
//! ffmpeg is killed once `max_frames` frames have arrived.
use niruaudio::wav;
use std::ffi::OsString;
use std::io::{Cursor, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

/// Extensions decoded natively (lower case, no dot).
pub const EXTS: &[&str] = &[
    "wav", "wave", "flac", "ogg", "oga", "mp3", "aif", "aiff", "aifc",
];
/// More extensions tried through ffmpeg when it is on PATH.
pub const FFMPEG_EXTS: &[&str] = &[
    "m4a", "aac", "opus", "wma", "mp4", "webm", "mka", "ape", "wv",
];

/// The largest file read into memory (longer files are cut there).
const MAX_READ: u64 = 1 << 30;
/// How long ffprobe and ffmpeg may run.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const FFMPEG_TIMEOUT: Duration = Duration::from_secs(120);
/// The rate ffmpeg resamples to when ffprobe gives nothing.
const FFMPEG_RATE: u32 = 48_000;

pub struct Decoded {
    pub rate: u32,
    /// One or two channels (more in the file: the first two; equal lengths).
    pub channels: Vec<Vec<f32>>,
    pub file_channels: usize,
    /// "WAV", "FLAC", "Ogg Vorbis", "MP3", "AIFF", or "ffmpeg".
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

fn le32(d: &[u8], i: usize) -> Option<u32> {
    d.get(i..i + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The length of an ID3v2 tag at the start (0 when there is none).
fn id3_len(d: &[u8]) -> usize {
    if d.len() < 10 || &d[0..3] != b"ID3" || d[6..10].iter().any(|b| b & 0x80 != 0) {
        return 0;
    }
    let size = d[6..10]
        .iter()
        .fold(0usize, |a, &b| (a << 7) | (b & 0x7f) as usize);
    let footer = if d[5] & 0x10 != 0 { 10 } else { 0 };
    (10 + size + footer).min(d.len())
}

/// An MPEG audio frame header (layer III only for the sizes).
#[derive(Clone, Copy, Debug)]
struct MpegHeader {
    mpeg1: bool,
    layer3: bool,
    mono: bool,
    crc: bool,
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
    let mut len = 0;
    if layer3 {
        const BR1: [usize; 15] = [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ];
        const BR2: [usize; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
        let rate = [44_100usize, 48_000, 32_000][sr]
            >> match version {
                3 => 0,
                2 => 1,
                _ => 2,
            };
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
        len,
    })
}

/// What the content says the file is, or the extension when it says nothing.
fn sniff(d: &[u8], ext: &str) -> Option<Kind> {
    if d.len() >= 12 && &d[0..4] == b"RIFF" && &d[8..12] == b"WAVE" {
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
    let tag = id3_len(d);
    if tag > 0 {
        // FLAC files sometimes carry an ID3v2 tag too.
        return Some(if d[tag..].starts_with(b"fLaC") {
            Kind::Flac
        } else {
            Kind::Mp3
        });
    }
    if mpeg_header(d).is_some() {
        return Some(Kind::Mp3);
    }
    match ext.to_ascii_lowercase().as_str() {
        "wav" | "wave" => Some(Kind::Wav),
        "flac" => Some(Kind::Flac),
        "ogg" | "oga" => Some(Kind::Ogg),
        "mp3" | "mp2" | "mpga" => Some(Kind::Mp3),
        "aif" | "aiff" | "aifc" => Some(Kind::Aiff),
        _ => None,
    }
}

/// Cut the channels to equal lengths and `max_frames`, and check that
/// something is left.
fn finish(
    rate: u32,
    mut channels: Vec<Vec<f32>>,
    file_channels: usize,
    format: &'static str,
    max_frames: usize,
) -> Result<Decoded, String> {
    channels.truncate(2);
    let len = channels
        .iter()
        .map(|c| c.len())
        .min()
        .unwrap_or(0)
        .min(max_frames);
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
    Ok(Decoded {
        rate,
        channels,
        file_channels,
        format,
    })
}

/// The bytes of a WAV file up to `max_frames` frames of its data chunk, so
/// a long file is not converted whole only to be cut.
fn wav_prefix(d: &[u8], max_frames: usize) -> &[u8] {
    let mut align = 0usize;
    let mut p = 12;
    while p + 8 <= d.len() {
        let id = &d[p..p + 4];
        let size = le32(d, p + 4).unwrap_or(0) as usize;
        let body = p + 8;
        if id == b"fmt " {
            align = d
                .get(body + 12..body + 14)
                .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
                .unwrap_or(0);
        } else if id == b"data" {
            if align == 0 {
                return d;
            }
            let end = body.saturating_add(max_frames.saturating_mul(align));
            return &d[..end.min(d.len())];
        }
        p = body.saturating_add(size).saturating_add(size & 1);
    }
    d
}

fn decode_wav(d: &[u8], max_frames: usize) -> Result<Decoded, String> {
    let w = wav::parse(wav_prefix(d, max_frames))?;
    finish(
        w.sample_rate,
        w.channels,
        w.file_channels,
        "WAV",
        max_frames,
    )
}

fn decode_flac(d: &[u8], max_frames: usize) -> Result<Decoded, String> {
    let d = &d[id3_len(d)..];
    let mut reader =
        claxon::FlacReader::new(Cursor::new(d)).map_err(|_| "broken FLAC file".to_string())?;
    let info = reader.streaminfo();
    let bits = info.bits_per_sample;
    let nch = info.channels as usize;
    if !(4..=32).contains(&bits) || nch == 0 {
        return Err("unsupported FLAC".into());
    }
    let scale = 1.0 / 2f64.powi(bits as i32 - 1);
    let keep = nch.min(2);
    let mut channels: Vec<Vec<f32>> = vec![Vec::new(); keep];
    let mut buf = Vec::new();
    let mut frames = reader.blocks();
    let mut broken = false;
    while channels[0].len() < max_frames {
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
    finish(info.sample_rate, channels, nch, "FLAC", max_frames)
}

fn decode_ogg(d: &[u8], max_frames: usize) -> Result<Decoded, String> {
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
    let keep = nch.min(2);
    let mut channels: Vec<Vec<f32>> = vec![Vec::new(); keep];
    let mut broken = false;
    while channels[0].len() < max_frames {
        match reader.read_dec_packet_generic::<Vec<Vec<f32>>>() {
            Ok(Some(pck)) => {
                // A chained file with fewer channels: stop there.
                if pck.len() < keep {
                    break;
                }
                for (out, src) in channels.iter_mut().zip(pck) {
                    out.extend(src);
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
    finish(rate, channels, nch, "Ogg Vorbis", max_frames)
}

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

fn decode_mp3(d: &[u8], max_frames: usize) -> Result<Decoded, String> {
    // minimp3 is handed at most this much at a time (it wants several
    // frames and takes the length as an i32).
    const WINDOW: usize = 1 << 18;
    let mut pos = id3_len(d);
    let (mut frames_total, mut delay, mut padding) = (0u64, 0usize, 0usize);
    let mut spf = 1152usize;
    if let Some(h) = mpeg_header(&d[pos..]) {
        if !h.mpeg1 {
            spf = 576;
        }
        if h.layer3 && h.len > 4 {
            if let Some((f, de, pa)) = d.get(pos..pos + h.len).and_then(|fr| xing(fr, &h)) {
                // The Xing/Info frame holds no audio: skip it.
                pos += h.len;
                (frames_total, delay, padding) = (f, de, pa);
            }
        }
    }
    let mut dec = nanomp3::Decoder::new();
    let mut pcm = vec![0.0f32; nanomp3::MAX_SAMPLES_PER_FRAME];
    let mut rate = 0u32;
    let mut nch = 0usize;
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
        if channels[0].len() >= max_frames {
            break;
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
    finish(rate, channels, nch, "MP3", max_frames)
}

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

fn decode_aiff(d: &[u8], max_frames: usize) -> Result<Decoded, String> {
    if d.len() < 12 || &d[0..4] != b"FORM" {
        return Err("not an AIFF file".into());
    }
    let aifc = &d[8..12] == b"AIFC";
    if !aifc && &d[8..12] != b"AIFF" {
        return Err("not an AIFF file".into());
    }
    let mut comm: Option<(usize, usize, usize, f64, [u8; 4])> = None;
    let mut ssnd: Option<&[u8]> = None;
    let mut p = 12;
    while p + 8 <= d.len() {
        let id = &d[p..p + 4];
        let size = be32(d, p + 4).unwrap_or(0) as usize;
        let start = p + 8;
        let body = &d[start..start.saturating_add(size).min(d.len())];
        if id == b"COMM" {
            if body.len() < 18 {
                return Err("broken AIFF format".into());
            }
            let ch = be16(body, 0).unwrap_or(0) as usize;
            let frames = be32(body, 2).unwrap_or(0) as usize;
            let bits = be16(body, 6).unwrap_or(0) as usize;
            let rate = extended(&body[8..18]);
            let mut comp = *b"NONE";
            if aifc {
                comp.copy_from_slice(body.get(18..22).ok_or("broken AIFF format")?);
            }
            comm = Some((ch, frames, bits, rate, comp));
        } else if id == b"SSND" {
            let off = be32(body, 0).ok_or("broken AIFF data")? as usize;
            ssnd = Some(body.get(8usize.saturating_add(off)..).unwrap_or(&[]));
        }
        p = start.saturating_add(size).saturating_add(size & 1);
    }
    let (ch, frames, bits, rate, comp) = comm.ok_or("AIFF without a format")?;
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
    let n = frames.min(data.len() / frame).min(max_frames);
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
    finish(rate.round() as u32, channels, ch, "AIFF", max_frames)
}

fn decode_kind(kind: Kind, bytes: &[u8], max_frames: usize) -> Result<Decoded, String> {
    // The decoders are written not to panic; this catches one that does
    // anyway in builds that unwind (release plugins abort instead).
    std::panic::catch_unwind(|| match kind {
        Kind::Wav => decode_wav(bytes, max_frames),
        Kind::Flac => decode_flac(bytes, max_frames),
        Kind::Ogg => decode_ogg(bytes, max_frames),
        Kind::Mp3 => decode_mp3(bytes, max_frames),
        Kind::Aiff => decode_aiff(bytes, max_frames),
    })
    .unwrap_or_else(|_| Err(format!("broken {} file", kind.name())))
}

fn limit(max_frames: usize) -> usize {
    if max_frames == 0 {
        usize::MAX
    } else {
        max_frames
    }
}

/// Decode from memory. `ext` is the file extension hint (any case); the
/// content is sniffed first (RIFF/WAVE, fLaC, OggS, FORM/AIFF|AIFC, ID3 or
/// an MPEG sync) and the hint only breaks ties.
/// `max_frames`: stop after this many frames (at the file's rate); long
/// files are cut, not refused. 0 means no limit.
pub fn decode_bytes(bytes: &[u8], ext: &str, max_frames: usize) -> Result<Decoded, String> {
    if bytes.is_empty() {
        return Err("the file is empty".into());
    }
    let kind = sniff(bytes, ext).ok_or("not a supported audio file")?;
    decode_kind(kind, bytes, limit(max_frames))
}

/// "install ffmpeg for .EXT", kept short for the display.
fn need_ffmpeg(ext: &str) -> String {
    let e: String = ext.chars().take(12).collect();
    format!("install ffmpeg for .{e}")
}

/// Read and decode a file; for an unknown or failing format, fall back to
/// ffmpeg when it is on PATH (at the file's own rate, see the module notes).
/// 0 as `max_frames` means no limit.
pub fn decode_file(path: &Path, max_frames: usize) -> Result<Decoded, String> {
    let max_frames = limit(max_frames);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let file = std::fs::File::open(path).map_err(|_| "cannot open the file".to_string())?;
    if file.metadata().map(|m| m.is_dir()).unwrap_or(false) {
        return Err("not a file".into());
    }
    let mut head = Vec::new();
    let mut file = file.take(MAX_READ);
    (&mut file)
        .take(16)
        .read_to_end(&mut head)
        .map_err(|_| "cannot read the file".to_string())?;
    if head.is_empty() {
        return Err("the file is empty".into());
    }
    let native = sniff(&head, &ext).is_some();
    let mut err = "not a supported audio file".to_string();
    if native {
        let mut bytes = head;
        file.read_to_end(&mut bytes)
            .map_err(|_| "cannot read the file".to_string())?;
        match decode_bytes(&bytes, &ext, max_frames) {
            Ok(d) => return Ok(d),
            Err(e) => err = e,
        }
        if !have_ffmpeg() {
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
    ffmpeg(path, max_frames).map_err(|e| if native { err } else { e })
}

/// Whether ffmpeg is on PATH (cached).
pub fn have_ffmpeg() -> bool {
    static HAVE: OnceLock<bool> = OnceLock::new();
    *HAVE.get_or_init(|| {
        Command::new("ffmpeg")
            .arg("-version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

/// Run a command and collect at most `max` bytes of its standard output.
/// Gives the output and whether it is complete (the command succeeded or
/// was stopped at `max`). The command is killed on timeout or at `max`.
fn run(mut cmd: Command, max: u64, timeout: Duration) -> Result<(Vec<u8>, bool), String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|_| "cannot start ffmpeg".to_string())?;
    let Some(mut out) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("cannot start ffmpeg".into());
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let ok = (&mut out).take(max).read_to_end(&mut buf).is_ok();
        let _ = tx.send((buf, ok));
    });
    match rx.recv_timeout(timeout) {
        Ok((buf, ok)) => {
            if buf.len() as u64 >= max {
                let _ = child.kill();
                let _ = child.wait();
                Ok((buf, true))
            } else {
                let status = child.wait().map(|s| s.success()).unwrap_or(false);
                Ok((buf, ok && status))
            }
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            Err("ffmpeg took too long".into())
        }
    }
}

/// The path as an ffmpeg input that cannot be taken for an option or a
/// network protocol.
fn ffmpeg_input(path: &Path) -> OsString {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut s = OsString::from("file:");
    s.push(abs.as_os_str());
    s
}

/// The rate and channel count of the first audio stream, from ffprobe.
fn probe(input: &OsString) -> Option<(u32, usize)> {
    let mut cmd = Command::new("ffprobe");
    cmd.args([
        "-v",
        "error",
        "-select_streams",
        "a:0",
        "-show_entries",
        "stream=sample_rate,channels",
        "-of",
        "default=noprint_wrappers=1",
    ])
    .arg(input);
    let (out, ok) = run(cmd, 4096, PROBE_TIMEOUT).ok()?;
    if !ok {
        return None;
    }
    let text = String::from_utf8_lossy(&out);
    let (mut rate, mut ch) = (None, None);
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("sample_rate=") {
            rate = v.trim().parse::<u32>().ok();
        } else if let Some(v) = line.strip_prefix("channels=") {
            ch = v.trim().parse::<usize>().ok();
        }
    }
    match (rate, ch) {
        (Some(r), Some(c)) if (8000..=768_000).contains(&r) && c > 0 => Some((r, c)),
        _ => None,
    }
}

fn ffmpeg(path: &Path, max_frames: usize) -> Result<Decoded, String> {
    let input = ffmpeg_input(path);
    let (rate, file_channels) = probe(&input).unwrap_or((FFMPEG_RATE, 2));
    let out_ch = file_channels.min(2);
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-nostdin", "-i"])
        .arg(&input)
        .args(["-vn", "-f", "f32le", "-ac"])
        .arg(out_ch.to_string())
        .arg("-ar")
        .arg(rate.to_string())
        .arg("-");
    let max = (max_frames as u64).saturating_mul(out_ch as u64 * 4);
    let (bytes, ok) = run(cmd, max, FFMPEG_TIMEOUT)?;
    let frame = out_ch * 4;
    let n = bytes.len() / frame;
    if !ok && n == 0 {
        return Err("ffmpeg could not read it".into());
    }
    let mut channels = vec![Vec::with_capacity(n); out_ch];
    for f in 0..n {
        for (c, out) in channels.iter_mut().enumerate() {
            let at = f * frame + c * 4;
            let b = &bytes[at..at + 4];
            out.push(f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        }
    }
    finish(rate, channels, file_channels, "ffmpeg", max_frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(n: usize, rate: f32, hz: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 / rate * hz * std::f32::consts::TAU).sin() * amp)
            .collect()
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

    #[test]
    fn wav() {
        let l = sine(1000, 44100.0, 440.0, 0.8);
        let r = sine(1000, 44100.0, 660.0, 0.4);
        let bytes = wav::write(44100, 24, false, &[l.clone(), r.clone()]);
        let d = decode_bytes(&bytes, "WAV", 0).unwrap();
        assert_eq!((d.rate, d.file_channels, d.format), (44100, 2, "WAV"));
        close(&d.channels[0], &l, 1e-6);
        close(&d.channels[1], &r, 1e-6);
        // The content wins over a wrong extension; max_frames cuts.
        let d = decode_bytes(&bytes, "mp3", 300).unwrap();
        assert_eq!(d.channels[0].len(), 300);
        assert_eq!(d.channels[1].len(), 300);
        close(&d.channels[0], &l[..300], 1e-6);
    }

    // ------------------------------------------------------ FLAC writer
    //
    // A tiny FLAC encoder: STREAMINFO, then fixed-size frames with VERBATIM
    // subframes, a CRC-8 on each frame header and a CRC-16 on each frame.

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

    fn flac(rate: u32, bits: u32, channels: &[Vec<f32>], block: usize) -> Vec<u8> {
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
        out.push(0x80);
        out.extend_from_slice(&34u32.to_be_bytes()[1..]);
        out.extend_from_slice(&si.out);
        let size_code = if bits == 16 { 0b100 } else { 0b110 };
        let mut at = 0;
        let mut num = 0u8;
        while at < frames {
            let bs = block.min(frames - at);
            // Fixed block size, 16-bit block size after the header, rate
            // from STREAMINFO, independent channels. Frame numbers stay
            // below 128 (one byte of UTF-8).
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
    fn flac_16_and_24_bit_mono_and_stereo() {
        let l = sine(3000, 48000.0, 440.0, 0.9);
        let r = sine(3000, 48000.0, 1000.0, 0.5);
        for bits in [16, 24] {
            for chans in [vec![l.clone()], vec![l.clone(), r.clone()]] {
                let bytes = flac(48000, bits, &chans, 1024);
                let d = decode_bytes(&bytes, "", 0).unwrap();
                assert_eq!((d.rate, d.format), (48000, "FLAC"));
                assert_eq!(d.file_channels, chans.len());
                assert_eq!(d.channels.len(), chans.len());
                for (a, b) in d.channels.iter().zip(&chans) {
                    close(a, b, 1e-4);
                }
                // Cut in the second frame.
                let d = decode_bytes(&bytes, "flac", 1500).unwrap();
                assert_eq!(d.channels[0].len(), 1500);
                // Truncated in the third frame: the first two remain.
                let d = decode_bytes(&bytes[..bytes.len() - 200], "flac", 0).unwrap();
                assert_eq!(d.channels[0].len(), 2048);
            }
        }
        let good = flac(48000, 16, std::slice::from_ref(&l), 1024);
        assert!(decode_bytes(b"fLaC\x80\x00\x00\x02xx", "flac", 0).is_err());
        assert!(decode_bytes(&good[..50], "flac", 0).is_err());
        let mut bad = good.clone();
        for b in bad[42..60].iter_mut() {
            *b ^= 0x5a;
        }
        assert_eq!(
            decode_bytes(&bad, "flac", 0).err().as_deref(),
            Some("broken FLAC file")
        );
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
        let mut out = b"FORM".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn aiff_and_aifc() {
        let l = sine(1000, 44100.0, 440.0, 0.9);
        let r = sine(1000, 44100.0, 660.0, 0.3);
        let st = [l.clone(), r.clone()];
        for (bits, comp, tol) in [
            (16, None, 1e-4),
            (24, None, 1e-6),
            (32, None, 1e-7),
            (16, Some(b"sowt"), 1e-4),
            (24, Some(b"NONE"), 1e-6),
            (32, Some(b"fl32"), 0.0),
        ] {
            let bytes = aiff(44100, bits, comp, &st);
            let d = decode_bytes(&bytes, "aif", 0).unwrap();
            assert_eq!((d.rate, d.file_channels, d.format), (44100, 2, "AIFF"));
            close(&d.channels[0], &l, tol);
            close(&d.channels[1], &r, tol);
        }
        let mono = aiff(22050, 16, None, std::slice::from_ref(&l));
        let d = decode_bytes(&mono, "", 10).unwrap();
        assert_eq!(
            (d.rate, d.channels.len(), d.channels[0].len()),
            (22050, 1, 10)
        );
        assert_eq!(extended(&ext80(96000)), 96000.0);
        let odd = aiff(44100, 16, Some(b"ulaw"), &st);
        assert!(decode_bytes(&odd, "aifc", 0).is_err());
    }

    // Fixtures made once with ffmpeg 6 (libvorbis, libmp3lame):
    //   ffmpeg -f lavfi -i "aevalsrc=0.5*sin(440*2*PI*t):s=44100:d=0.5" \
    //     -c:a libvorbis -q:a 0 -map_metadata -1 -fflags +bitexact sine440.ogg
    //   ffmpeg -f lavfi -i "aevalsrc=0.5*sin(440*2*PI*t):s=44100:d=0.5" \
    //     -c:a libmp3lame -b:a 32k -map_metadata -1 -fflags +bitexact \
    //     -id3v2_version 0 -write_id3v1 0 sine440.mp3
    // and the stereo ones with
    //   "aevalsrc=0.5*sin(440*2*PI*t)|0.25*sin(660*2*PI*t):s=48000:d=0.5",
    //   48k for the MP3, into sine440_660_stereo.ogg and .mp3.
    const OGG: &[u8] = include_bytes!("../testdata/sine440.ogg");
    const OGG2: &[u8] = include_bytes!("../testdata/sine440_660_stereo.ogg");
    const MP3: &[u8] = include_bytes!("../testdata/sine440.mp3");
    const MP32: &[u8] = include_bytes!("../testdata/sine440_660_stereo.mp3");

    fn check_tone(d: &Decoded, rate: u32, hz: &[f64], tol_len: f64) {
        assert_eq!(d.rate, rate);
        assert_eq!(d.channels.len(), hz.len());
        let secs = d.channels[0].len() as f64 / rate as f64;
        assert!((secs - 0.5).abs() <= tol_len, "{} s", secs);
        for (c, &f) in d.channels.iter().zip(hz) {
            let p = pitch(c, rate);
            assert!((p / f - 1.0).abs() < 0.01, "{p} Hz, want {f}");
        }
    }

    #[test]
    fn ogg_vorbis() {
        let d = decode_bytes(OGG, "ogg", 0).unwrap();
        assert_eq!(d.format, "Ogg Vorbis");
        check_tone(&d, 44100, &[440.0], 0.005);
        let d = decode_bytes(OGG2, "", 0).unwrap();
        check_tone(&d, 48000, &[440.0, 660.0], 0.005);
        assert_eq!(decode_bytes(OGG, "", 1000).unwrap().channels[0].len(), 1000);
        // Truncated: what decoded before the cut (the audio of these short
        // files sits in one page, so cutting it leaves none).
        if let Ok(d) = decode_bytes(&OGG2[..OGG2.len() * 2 / 3], "ogg", 0) {
            assert!(d.channels[0].len() < 24000);
        }
    }

    #[test]
    fn mp3() {
        let d = decode_bytes(MP3, "mp3", 0).unwrap();
        assert_eq!((d.format, d.file_channels), ("MP3", 1));
        // The Info tag gives the encoder delay and padding: exact length.
        check_tone(&d, 44100, &[440.0], 0.001);
        let d = decode_bytes(MP32, "", 0).unwrap();
        check_tone(&d, 48000, &[440.0, 660.0], 0.001);
        assert_eq!(decode_bytes(MP3, "", 1000).unwrap().channels[0].len(), 1000);
        // Behind an ID3v2 tag, and without the Info frame.
        let mut tagged = b"ID3\x03\x00\x00\x00\x00\x00\x0aTAGGEDDATA".to_vec();
        tagged.extend_from_slice(MP3);
        let d = decode_bytes(&tagged, "", 0).unwrap();
        check_tone(&d, 44100, &[440.0], 0.001);
        let info_len = mpeg_header(MP3).unwrap().len;
        let d = decode_bytes(&MP3[info_len..], "mp3", 0).unwrap();
        check_tone(&d, 44100, &[440.0], 0.1);
        // Truncated.
        let d = decode_bytes(&MP3[..MP3.len() / 2], "mp3", 0).unwrap();
        assert!(d.channels[0].len() < 22050);
    }

    #[test]
    fn hostile_input_gives_errors() {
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
            wav::write(44100, 16, false, std::slice::from_ref(&l)),
            flac(44100, 16, std::slice::from_ref(&l), 256),
            aiff(44100, 16, None, std::slice::from_ref(&l)),
            OGG.to_vec(),
            MP3.to_vec(),
        ];
        for ext in ["wav", "flac", "ogg", "mp3", "aiff", "", "xyz"] {
            assert!(decode_bytes(&[], ext, 0).is_err());
            assert!(decode_bytes(&junk, ext, 0).is_err(), "{ext}");
            assert!(decode_bytes(b"\xff", ext, 0).is_err());
        }
        for good in &samples {
            let magic = &good[..4];
            // The header alone, the header and garbage, and every short cut.
            for n in [4, 8, 12, 16, 20, 30, 40, 44] {
                assert!(decode_bytes(&good[..n], "", 0).is_err(), "{magic:?} {n}");
            }
            let mut g = good[..12].to_vec();
            g.extend_from_slice(&junk);
            assert!(decode_bytes(&g, "", 0).is_err(), "{magic:?} junk");
            for n in (0..good.len()).step_by(97) {
                let _ = decode_bytes(&good[..n], "", 0);
            }
            // Garbage in the middle: anything but a panic.
            let mut m = good.clone();
            let mid = m.len() / 3;
            let end = (mid + 300).min(m.len());
            m[mid..end].copy_from_slice(&junk[..end - mid]);
            let _ = decode_bytes(&m, "", 0);
        }
        assert_eq!(
            decode_bytes(&junk, "xyz", 0).err().as_deref(),
            Some("not a supported audio file")
        );
    }

    #[test]
    fn files_and_ffmpeg() {
        let dir = std::env::temp_dir().join(format!("niruref-decode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let l = sine(4410, 44100.0, 440.0, 0.5);
        let w = dir.join("a.wav");
        std::fs::write(&w, wav::write(44100, 16, false, std::slice::from_ref(&l))).unwrap();
        let d = decode_file(&w, 0).unwrap();
        assert_eq!((d.format, d.channels[0].len()), ("WAV", 4410));
        // A WAV with an unknown extension is still found by its content.
        let w2 = dir.join("a.sample");
        std::fs::copy(&w, &w2).unwrap();
        assert_eq!(decode_file(&w2, 100).unwrap().channels[0].len(), 100);
        let junk = dir.join("noise.m4a");
        std::fs::write(&junk, [7u8; 300]).unwrap();
        let e = decode_file(&junk, 0).err().unwrap();
        if !have_ffmpeg() {
            assert_eq!(e, "install ffmpeg for .m4a");
        }
        assert!(e.len() <= 34, "{e}");
        let other = dir.join("noise.xyz");
        std::fs::write(&other, [7u8; 300]).unwrap();
        assert!(decode_file(&other, 0).is_err());
        assert!(decode_file(&dir.join("missing.wav"), 0).is_err());
        assert!(decode_file(&dir, 0).is_err());
        let empty = dir.join("empty.wav");
        std::fs::write(&empty, []).unwrap();
        assert_eq!(
            decode_file(&empty, 0).err().as_deref(),
            Some("the file is empty")
        );
        if have_ffmpeg() {
            // A Matroska file (a name starting with a dash) goes to ffmpeg.
            let mka = dir.join("-tone.mka");
            let ok = Command::new("ffmpeg")
                .args(["-v", "error", "-nostdin", "-y", "-i"])
                .arg(&w)
                .args(["-c:a", "pcm_s16le"])
                .arg(&mka)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                let d = decode_file(&mka, 0).unwrap();
                assert_eq!((d.format, d.rate, d.file_channels), ("ffmpeg", 44100, 1));
                assert_eq!(d.channels.len(), 1);
                assert!((d.channels[0].len() as i64 - 4410).abs() < 10);
                assert!((pitch(&d.channels[0], 44100) / 440.0 - 1.0).abs() < 0.01);
                assert_eq!(decode_file(&mka, 1000).unwrap().channels[0].len(), 1000);
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

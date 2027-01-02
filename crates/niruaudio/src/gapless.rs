//! 1.21 import of compressed audio (NIRUDAW drops): MP3 and Ogg Vorbis
//! decoded with the encoder's delay and padding taken away, so the audio
//! starts and ends on the same sample as the file that was encoded, and
//! the title tag for a name.
//!
//! - MP3: the Xing/Info frame's LAME (or Lavc) extension says the
//!   encoder delay and the padding; the decoder (`nanomp3`, a port of
//!   minimp3) adds 529 samples of its own (528 + 1, the hybrid filter
//!   bank), so the first `delay + 529` samples go and the length is
//!   `frames * samples_per_frame - delay - padding`. The Info frame itself
//!   is no audio and is never decoded. An MP3 without that frame is only
//!   moved by the decoder's 529 (its encoder's delay is not known). An
//!   ID3v1 or APE tag at the end is cut off first (the decoder would lose
//!   the last frame to it).
//! - Ogg Vorbis: the first packet primes the decoder (no samples, as
//!   the format says), and the last page's granule position is the
//!   stream's length: what the last packet decodes past it goes.
//! - Ogg Opus and M4A (AAC): no decoder; said in words.
//!
//! Other formats decode as `audiofile` does (no tags, nothing trimmed).
use std::io::Cursor;
use std::path::Path;

/// A file decoded for an import.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decoded {
    /// One or two channels.
    pub channels: Vec<Vec<f32>>,
    pub rate: u32,
    /// A lossy source's format ("MP3", "OGG VORBIS"); None: lossless.
    pub lossy: Option<&'static str>,
    /// The title tag (ID3v2 TIT2/TT2, ID3v1, Vorbis TITLE), when set.
    pub title: Option<String>,
    /// Frames taken away at the start and at the end (gapless).
    pub trimmed: (usize, usize),
}

/// The decoder delay of minimp3 (and so `nanomp3`).
pub const MP3_DECODER_DELAY: usize = 529;

/// Decode `path` for an import, at most `max` frames.
pub fn decode(path: &Path, max: usize) -> Result<Decoded, String> {
    let bytes = std::fs::read(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "not found".to_string(),
        _ => e.to_string(),
    })?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    decode_bytes(&bytes, &ext, max)
}

/// `decode` from memory.
pub fn decode_bytes(d: &[u8], ext: &str, max: usize) -> Result<Decoded, String> {
    if d.len() >= 12 && &d[4..8] == b"ftyp" {
        return Err("M4A (AAC) is not supported: convert it to FLAC, WAV or MP3".into());
    }
    if d.len() >= 12 && &d[0..4] == b"OggS" {
        if d[..d.len().min(100)].windows(8).any(|w| w == b"OpusHead") {
            return Err("Ogg Opus is not supported: convert it to FLAC, WAV or MP3".into());
        }
        return ogg(d, max);
    }
    let riff = d.len() >= 4 && (&d[0..4] == b"RIFF" || &d[0..4] == b"RF64" || &d[0..4] == b"FORM");
    let flac = d.len() >= 4 && (&d[0..4] == b"fLaC" || (&d[0..3] == b"ID3" && ext == "flac"));
    let mp3 = !riff
        && !flac
        && d.len() >= 12
        && (&d[0..3] == b"ID3" || (d[0] == 0xff && d[1] & 0xe0 == 0xe0) || ext == "mp3");
    if mp3 {
        return mp3_gapless(d, max);
    }
    let (channels, rate) = crate::audiofile::decode_bytes_limit(d, ext, max)?;
    Ok(Decoded {
        channels,
        rate,
        ..Default::default()
    })
}

// ------------------------------------------------------------------ MP3

/// An MPEG audio layer III frame header.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    len: usize,
    rate: u32,
    spf: usize,
    /// Side information bytes (after the header and its CRC).
    side: usize,
    crc: bool,
}

fn frame_at(d: &[u8], i: usize) -> Option<Frame> {
    let h = d.get(i..i + 4)?;
    if h[0] != 0xff || h[1] & 0xe0 != 0xe0 {
        return None;
    }
    let ver = (h[1] >> 3) & 3; // 3 MPEG-1, 2 MPEG-2, 0 MPEG-2.5
    let layer = (h[1] >> 1) & 3; // 1 layer III
    if ver == 1 || layer != 1 {
        return None;
    }
    let br_i = (h[2] >> 4) as usize;
    let sr_i = ((h[2] >> 2) & 3) as usize;
    if br_i == 0 || br_i == 15 || sr_i == 3 {
        return None;
    }
    const BR1: [u32; 15] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const BR2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    const SR: [u32; 3] = [44_100, 48_000, 32_000];
    let mpeg1 = ver == 3;
    // MPEG-2 halves the rate, MPEG-2.5 quarters it.
    let shift = match ver {
        3 => 0,
        2 => 1,
        _ => 2,
    };
    let rate = SR[sr_i] >> shift;
    let br = if mpeg1 { BR1[br_i] } else { BR2[br_i] } * 1000;
    let pad = ((h[2] >> 1) & 1) as usize;
    let per = if mpeg1 { 144 } else { 72 };
    let len = (per * br / rate) as usize + pad;
    let mono = h[3] >> 6 == 3;
    let side = match (mpeg1, mono) {
        (true, true) => 17,
        (true, false) => 32,
        (false, true) => 9,
        (false, false) => 17,
    };
    Some(Frame {
        len,
        rate,
        spf: if mpeg1 { 1152 } else { 576 },
        side,
        crc: h[1] & 1 == 0,
    })
}

/// What the Xing/Info frame says: the frames after it, and the LAME
/// extension's encoder delay and padding.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gapless {
    pub frames: Option<u32>,
    pub delay: Option<(usize, usize)>,
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// The Xing/Info frame at `at` (a frame `f`), if it is one.
fn xing(d: &[u8], at: usize, f: &Frame) -> Option<Gapless> {
    let end = (at + f.len).min(d.len());
    let fr = &d[at..end];
    let base = 4 + if f.crc { 2 } else { 0 } + f.side;
    // Some encoders count no CRC: the tag where it is.
    let tag = [base, 4 + f.side]
        .into_iter()
        .find(|&t| matches!(fr.get(t..t + 4), Some(b"Xing") | Some(b"Info")))?;
    let flags = be32(fr.get(tag + 4..tag + 8)?);
    let mut p = tag + 8;
    let mut g = Gapless::default();
    if flags & 1 != 0 {
        g.frames = Some(be32(fr.get(p..p + 4)?));
        p += 4;
    }
    if flags & 2 != 0 {
        p += 4;
    }
    if flags & 4 != 0 {
        p += 100;
    }
    if flags & 8 != 0 {
        p += 4;
    }
    // The LAME extension ("LAME3.100", "Lavc61.19", "Lavf..."): the delay
    // and the padding, 12 bits each, 21 bytes in.
    let ext = fr.get(p..p + 24)?;
    if ext[..4].iter().all(|c| c.is_ascii_alphanumeric()) {
        let (a, b, c) = (ext[21] as usize, ext[22] as usize, ext[23] as usize);
        g.delay = Some(((a << 4) | (b >> 4), ((b & 15) << 8) | c));
    }
    Some(g)
}

/// The first frame: where it is (after an ID3v2 tag and any junk, two
/// frames in a row, so a stray 0xff in the tag's padding does not count).
fn first_frame(d: &[u8]) -> Option<(usize, Frame)> {
    let mut i = id3v2_len(d);
    let stop = (i + (1 << 16)).min(d.len());
    while i < stop {
        if let Some(f) = frame_at(d, i) {
            let next = i + f.len;
            if next >= d.len() || frame_at(d, next).is_some_and(|n| n.rate == f.rate) {
                return Some((i, f));
            }
        }
        i += 1;
    }
    None
}

/// MP3 with the encoder delay and padding trimmed.
fn mp3_gapless(d: &[u8], max: usize) -> Result<Decoded, String> {
    let title = id3v2_title(d).or_else(|| id3v1_title(d));
    let mut skip = MP3_DECODER_DELAY;
    let mut want: Option<usize> = None;
    let mut from = 0;
    if let Some((at, f)) = first_frame(d) {
        if let Some(g) = xing(d, at, &f) {
            // The Info frame is no audio: decoding starts after it.
            from = at + f.len;
            if let Some((delay, pad)) = g.delay {
                skip = delay + MP3_DECODER_DELAY;
                want = g
                    .frames
                    .map(|n| (n as usize * f.spf).saturating_sub(delay + pad));
            }
        }
    }
    // An ID3v1 or APE tag at the end is no frame: left there, the decoder
    // takes the last frame for junk before it (its next header does not
    // match) and loses it.
    let end = d.len() - tail_tags_len(d);
    let body = if from < end { &d[from..end] } else { d };
    let limit = max.saturating_add(skip);
    let (mut ch, rate) = crate::audiofile::decode_bytes_limit(body, "mp3", limit)
        .map_err(|e| format!("MP3: {e}"))?;
    let n = ch.first().map_or(0, |c| c.len());
    let s = skip.min(n);
    let len = want.unwrap_or(n - s).min(n - s).min(max);
    for c in ch.iter_mut() {
        c.drain(..s);
        c.truncate(len);
    }
    if len == 0 {
        return Err("MP3: no audio frames".into());
    }
    Ok(Decoded {
        channels: ch,
        rate,
        lossy: Some("MP3"),
        title,
        trimmed: (s, n - s - len),
    })
}

/// The bytes of ID3v1 and APEv2 tags at the end of an MP3.
fn tail_tags_len(d: &[u8]) -> usize {
    let mut cut = 0;
    for _ in 0..2 {
        let e = &d[..d.len() - cut];
        if e.len() >= 128 && &e[e.len() - 128..e.len() - 125] == b"TAG" {
            cut += 128;
            continue;
        }
        if e.len() >= 32 && &e[e.len() - 32..e.len() - 24] == b"APETAGEX" {
            let f = &e[e.len() - 32..];
            let size = u32::from_le_bytes([f[12], f[13], f[14], f[15]]) as usize;
            let flags = u32::from_le_bytes([f[20], f[21], f[22], f[23]]);
            let all = size + if flags & (1 << 31) != 0 { 32 } else { 0 };
            if all <= e.len() {
                cut += all;
                continue;
            }
        }
        break;
    }
    cut
}

// ------------------------------------------------------------------ Ogg

fn ogg(d: &[u8], max: usize) -> Result<Decoded, String> {
    let mut r = lewton::inside_ogg::OggStreamReader::new(Cursor::new(d))
        .map_err(|_| "broken Ogg Vorbis file".to_string())?;
    let rate = r.ident_hdr.audio_sample_rate;
    let nch = r.ident_hdr.audio_channels as usize;
    if nch == 0 || !(1000..=1_536_000).contains(&rate) {
        return Err("broken Ogg Vorbis file".into());
    }
    let title = r
        .comment_hdr
        .comment_list
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("TITLE"))
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let keep = nch.min(2);
    let mut ch: Vec<Vec<f32>> = vec![Vec::new(); keep];
    while ch[0].len() < max {
        match r.read_dec_packet_generic::<Vec<Vec<f32>>>() {
            Ok(Some(p)) => {
                if p.len() < keep {
                    break;
                }
                for (out, src) in ch.iter_mut().zip(p) {
                    out.extend(src);
                }
            }
            _ => break,
        }
    }
    // The last page's granule position is the stream's length: what the
    // last packet decodes past it is padding.
    let n = ch[0].len();
    let len = r
        .get_last_absgp()
        .map_or(n, |gp| (gp as usize).min(n))
        .min(max);
    for c in ch.iter_mut() {
        c.truncate(len);
        for v in c.iter_mut() {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
    }
    if ch[0].is_empty() {
        return Err("no audio in the file".into());
    }
    Ok(Decoded {
        channels: ch,
        rate,
        lossy: Some("OGG VORBIS"),
        title,
        trimmed: (0, n - len),
    })
}

// ------------------------------------------------------------------ tags

fn id3v2_len(d: &[u8]) -> usize {
    if d.len() >= 10 && &d[0..3] == b"ID3" {
        let s = synchsafe(&d[6..10]);
        (10 + s + if d[5] & 0x10 != 0 { 10 } else { 0 }).min(d.len())
    } else {
        0
    }
}

fn synchsafe(b: &[u8]) -> usize {
    b.iter().fold(0, |a, &x| (a << 7) | (x as usize & 0x7f))
}

/// The text of an ID3v2 text frame (its encoding byte first).
fn id3_text(b: &[u8]) -> Option<String> {
    let (&enc, t) = b.split_first()?;
    let s = match enc {
        0 => t
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as char)
            .collect(),
        3 => String::from_utf8_lossy(t.split(|&c| c == 0).next().unwrap_or(&[])).into_owned(),
        1 | 2 => {
            let mut t = t;
            let mut be = enc == 2;
            if t.len() >= 2 && (t[..2] == [0xff, 0xfe] || t[..2] == [0xfe, 0xff]) {
                be = t[0] == 0xfe;
                t = &t[2..];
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
                .take_while(|&c| c != 0)
                .collect();
            String::from_utf16_lossy(&u)
        }
        _ => return None,
    };
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// The title of an ID3v2 tag (TIT2, or TT2 in version 2.2).
fn id3v2_title(d: &[u8]) -> Option<String> {
    if d.len() < 10 || &d[0..3] != b"ID3" {
        return None;
    }
    let ver = d[3];
    let flags = d[5];
    if flags & 0x80 != 0 {
        // Unsynchronised: rare, left alone.
        return None;
    }
    let end = id3v2_len(d).min(d.len());
    let mut p = 10;
    if flags & 0x40 != 0 && ver >= 3 {
        let n = d.get(10..14)?;
        p += if ver == 4 {
            synchsafe(n)
        } else {
            be32(n) as usize + 4
        };
    }
    let (id_len, head) = if ver == 2 { (3, 6) } else { (4, 10) };
    while p + head <= end {
        let id = &d[p..p + id_len];
        if id[0] == 0 {
            break;
        }
        let size = match ver {
            2 => (d[p + 3] as usize) << 16 | (d[p + 4] as usize) << 8 | d[p + 5] as usize,
            4 => synchsafe(&d[p + 4..p + 8]),
            _ => be32(&d[p + 4..p + 8]) as usize,
        };
        let body = d.get(p + head..(p + head + size).min(end))?;
        if id == b"TIT2" || id == b"TT2" {
            return id3_text(body);
        }
        p += head + size;
    }
    None
}

/// The title of an ID3v1 tag (the last 128 bytes).
fn id3v1_title(d: &[u8]) -> Option<String> {
    let t = d.get(d.len().checked_sub(128)?..)?;
    if &t[..3] != b"TAG" {
        return None;
    }
    let s: String = t[3..33]
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as char)
        .collect();
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id3_titles_read_in_every_encoding() {
        let frame = |ver: u8, body: &[u8]| {
            let mut f = b"TIT2".to_vec();
            let n = body.len() as u32;
            if ver == 4 {
                f.extend([
                    (n >> 21) as u8 & 0x7f,
                    (n >> 14) as u8 & 0x7f,
                    (n >> 7) as u8 & 0x7f,
                    n as u8 & 0x7f,
                ]);
            } else {
                f.extend(n.to_be_bytes());
            }
            f.extend([0, 0]);
            f.extend(body);
            let mut t = vec![b'I', b'D', b'3', ver, 0, 0];
            let s = f.len() as u32 + 10;
            t.extend([
                (s >> 21) as u8 & 0x7f,
                (s >> 14) as u8 & 0x7f,
                (s >> 7) as u8 & 0x7f,
                s as u8 & 0x7f,
            ]);
            t.extend(f);
            t.extend([0u8; 10]);
            t
        };
        assert_eq!(
            id3v2_title(&frame(3, b"\x00Night Hymn\x00")).as_deref(),
            Some("Night Hymn")
        );
        assert_eq!(
            id3v2_title(&frame(4, "\u{3}Fr\u{f6}st".as_bytes())).as_deref(),
            Some("Fr\u{f6}st")
        );
        let mut u16le = vec![1u8, 0xff, 0xfe];
        for c in "Åsa".encode_utf16() {
            u16le.extend(c.to_le_bytes());
        }
        assert_eq!(id3v2_title(&frame(3, &u16le)).as_deref(), Some("Åsa"));
        let mut v1 = vec![0u8; 200];
        let at = v1.len() - 128;
        v1[at..at + 3].copy_from_slice(b"TAG");
        v1[at + 3..at + 8].copy_from_slice(b"Runes");
        assert_eq!(id3v1_title(&v1).as_deref(), Some("Runes"));
        assert_eq!(id3v1_title(&[0u8; 100]), None);
    }

    /// The files under tests/fixtures/gapless were encoded (LAME 3.100
    /// and FFmpeg 7.1: libmp3lame, libvorbis, libopus, aac) from half a
    /// second of this: a 220 Hz tone and, at 0.2 s, a 20 ms 2 kHz burst;
    /// stereo files have the tone upside down on the right.
    fn burst(rate: u32) -> (usize, Vec<f32>) {
        let (b, l) = (rate as usize / 5, rate as usize / 50);
        let t = (0..l)
            .map(|k| {
                let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * k as f64 / l as f64).cos();
                (0.5 * (2.0 * std::f64::consts::PI * 2000.0 * k as f64 / rate as f64).sin() * w)
                    as f32
            })
            .collect();
        (b, t)
    }

    /// Where the burst is in `x` against where it was encoded (samples).
    fn lag(x: &[f32], rate: u32) -> i64 {
        let (b, t) = burst(rate);
        let mut best = (f64::MIN, 0i64);
        for lag in -1500i64..=3000 {
            let at = b as i64 + lag;
            if at < 0 || at as usize + t.len() > x.len() {
                continue;
            }
            let s: f64 = t
                .iter()
                .enumerate()
                .map(|(k, v)| *v as f64 * x[at as usize + k] as f64)
                .sum();
            if s > best.0 {
                best = (s, lag);
            }
        }
        best.1
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/gapless")
            .join(name)
    }

    #[test]
    fn mp3_and_vorbis_start_and_end_on_the_encoded_samples() {
        for (name, rate, chans, lossy) in [
            ("cbr44s.mp3", 44_100, 2, "MP3"),
            ("lavc44s.mp3", 44_100, 2, "MP3"),
            ("vbr48m.mp3", 48_000, 1, "MP3"),
            ("mpeg2-22m.mp3", 22_050, 1, "MP3"),
            ("vorb44s.ogg", 44_100, 2, "OGG VORBIS"),
            ("vorb48m.ogg", 48_000, 1, "OGG VORBIS"),
        ] {
            let d = decode(&fixture(name), usize::MAX).unwrap();
            let (old, _) = crate::audiofile::decode(&fixture(name)).unwrap();
            eprintln!(
                "{name}: trimmed {:?}, the old decode was {} frames, the burst {} late",
                d.trimmed,
                old[0].len(),
                lag(&old[0], rate)
            );
            assert_eq!(d.rate, rate, "{name}");
            assert_eq!(d.channels.len(), chans, "{name}");
            assert_eq!(d.lossy, Some(lossy), "{name}");
            assert_eq!(
                d.channels[0].len(),
                rate as usize / 2,
                "{name}: the encoded length"
            );
            assert_eq!(lag(&d.channels[0], rate), 0, "{name}: on the same sample");
            if chans == 2 {
                // The right channel is the left upside down (the tone).
                let x: f32 = (1000..2000)
                    .map(|i| d.channels[0][i] + d.channels[1][i])
                    .map(f32::abs)
                    .sum();
                assert!(x < 300.0, "{name}: right is right ({x})");
            }
        }
        // No Info frame (LAME leaves it out of a frame too small for it):
        // only the decoder's own delay goes, the encoder's 576 stay.
        let d = decode(&fixture("notag22m.mp3"), usize::MAX).unwrap();
        assert_eq!(d.trimmed.0, MP3_DECODER_DELAY);
        assert_eq!(lag(&d.channels[0], 22_050), 576);
        // A limit still holds.
        let d = decode(&fixture("cbr44s.mp3"), 1000).unwrap();
        assert_eq!(d.channels[0].len(), 1000);
    }

    #[test]
    fn titles_come_from_the_tags() {
        let t = |n: &str| decode(&fixture(n), usize::MAX).unwrap().title;
        assert_eq!(t("cbr44s.mp3").as_deref(), Some("Night Hymn"));
        assert_eq!(t("lavc44s.mp3").as_deref(), Some("Ffmpeg Title"));
        assert_eq!(t("vorb44s.ogg").as_deref(), Some("Frost Over the Barrow"));
        assert_eq!(t("vbr48m.mp3"), None);
        assert!(decode(&fixture("opus48m.opus"), 10)
            .unwrap_err()
            .contains("Opus"));
        assert!(decode(&fixture("aac44s.m4a"), 10)
            .unwrap_err()
            .contains("M4A"));
    }

    #[test]
    fn opus_and_m4a_say_so() {
        let mut m4a = vec![0u8, 0, 0, 24];
        m4a.extend(b"ftypM4A \x00\x00\x00\x00");
        assert!(decode_bytes(&m4a, "m4a", 10).unwrap_err().contains("M4A"));
        let mut opus = b"OggS".to_vec();
        opus.extend([0u8; 24]);
        opus.extend(b"OpusHead");
        opus.extend([0u8; 20]);
        assert!(decode_bytes(&opus, "opus", 10)
            .unwrap_err()
            .contains("Opus"));
    }
}

//! Audio files for samples and kits (0.23): WAV (the kit's reader), AIFF
//! and AIFC, FLAC (`claxon`), Ogg Vorbis (`lewton`) and MP3 (`nanomp3`),
//! the same pure Rust decoders NIRUSAMPLE uses. The content decides the
//! format; the extension only breaks a tie. Runs on the loader or a
//! worker thread, never on the audio thread.
use std::io::Cursor;
use std::path::Path;

/// The extensions a sample or a kit's file may have (lower case).
pub const EXTS: &[&str] = &[
    "wav", "wave", "aif", "aiff", "aifc", "flac", "ogg", "oga", "mp3",
];

/// The longest file read (frames at its own rate): ten minutes at 96 kHz.
/// Samplers and players use this; a DAW import uses `LONG_FRAMES`.
pub const MAX_FRAMES: usize = 600 * 96_000;

/// The longest file a DAW import reads (frames at its own rate): three
/// hours at 96 kHz, so a whole recording comes in, never cut short.
pub const LONG_FRAMES: usize = 3 * 3600 * 96_000;

/// Whether `path` has one of `EXTS`.
pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Read and decode a file: one or two channels and the rate.
pub fn decode(path: &Path) -> Result<(Vec<Vec<f32>>, u32), String> {
    decode_limit(path, MAX_FRAMES)
}

/// `decode`, reading at most `max` frames (`LONG_FRAMES` for an import).
pub fn decode_limit(path: &Path, max: usize) -> Result<(Vec<Vec<f32>>, u32), String> {
    let bytes = std::fs::read(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "not found".to_string(),
        _ => e.to_string(),
    })?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    decode_bytes_limit(&bytes, &ext, max)
}

/// Decode from memory.
pub fn decode_bytes(d: &[u8], ext: &str) -> Result<(Vec<Vec<f32>>, u32), String> {
    decode_bytes_limit(d, ext, MAX_FRAMES)
}

/// `decode_bytes`, reading at most `max` frames.
pub fn decode_bytes_limit(d: &[u8], ext: &str, max: usize) -> Result<(Vec<Vec<f32>>, u32), String> {
    if d.len() < 12 {
        return Err("not an audio file".into());
    }
    let r = std::panic::catch_unwind(|| {
        if &d[0..4] == b"RIFF" || &d[0..4] == b"RF64" {
            wav(d)
        } else if &d[0..4] == b"FORM" {
            aiff(d, max)
        } else if &d[0..4] == b"OggS" {
            ogg(d, max)
        } else if &d[0..4] == b"fLaC" || (&d[0..3] == b"ID3" && ext == "flac") {
            flac(d, max)
        } else if &d[0..3] == b"ID3" || (d[0] == 0xff && d[1] & 0xe0 == 0xe0) || ext == "mp3" {
            mp3(d, max)
        } else {
            Err("not a supported audio file".into())
        }
    })
    .unwrap_or_else(|_| Err("broken audio file".into()))?;
    finish(r, max)
}

fn finish(
    (mut ch, rate): (Vec<Vec<f32>>, u32),
    max: usize,
) -> Result<(Vec<Vec<f32>>, u32), String> {
    ch.truncate(2);
    let n = ch.iter().map(|c| c.len()).min().unwrap_or(0).min(max);
    for c in ch.iter_mut() {
        c.truncate(n);
        for v in c.iter_mut() {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
    }
    if n == 0 {
        return Err("no audio in the file".into());
    }
    if !(1000..=1_536_000).contains(&rate) {
        return Err("unsupported sample rate".into());
    }
    Ok((ch, rate))
}

fn wav(d: &[u8]) -> Result<(Vec<Vec<f32>>, u32), String> {
    let w = crate::wav::parse(d)?;
    Ok((w.channels, w.sample_rate))
}

fn id3_len(d: &[u8]) -> usize {
    if d.len() >= 10 && &d[0..3] == b"ID3" {
        let s = ((d[6] as usize & 0x7f) << 21)
            | ((d[7] as usize & 0x7f) << 14)
            | ((d[8] as usize & 0x7f) << 7)
            | (d[9] as usize & 0x7f);
        (10 + s + if d[5] & 0x10 != 0 { 10 } else { 0 }).min(d.len())
    } else {
        0
    }
}

fn flac(d: &[u8], max: usize) -> Result<(Vec<Vec<f32>>, u32), String> {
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
    let mut ch: Vec<Vec<f32>> = vec![Vec::new(); keep];
    let mut buf = Vec::new();
    let mut frames = reader.blocks();
    while ch[0].len() < max {
        match frames.read_next_or_eof(buf) {
            Ok(Some(block)) => {
                if (block.channels() as usize) < keep {
                    break;
                }
                for (c, out) in ch.iter_mut().enumerate() {
                    out.extend(
                        block
                            .channel(c as u32)
                            .iter()
                            .map(|&v| (v as f64 * scale) as f32),
                    );
                }
                buf = block.into_buffer();
            }
            _ => break,
        }
    }
    Ok((ch, info.sample_rate))
}

fn ogg(d: &[u8], max: usize) -> Result<(Vec<Vec<f32>>, u32), String> {
    if d[..d.len().min(100)].windows(8).any(|w| w == b"OpusHead") {
        return Err("Ogg Opus is not supported".into());
    }
    let mut reader = lewton::inside_ogg::OggStreamReader::new(Cursor::new(d))
        .map_err(|_| "broken Ogg Vorbis file".to_string())?;
    let rate = reader.ident_hdr.audio_sample_rate;
    let nch = reader.ident_hdr.audio_channels as usize;
    if nch == 0 {
        return Err("broken Ogg Vorbis file".into());
    }
    let keep = nch.min(2);
    let mut ch: Vec<Vec<f32>> = vec![Vec::new(); keep];
    while ch[0].len() < max {
        match reader.read_dec_packet_generic::<Vec<Vec<f32>>>() {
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
    Ok((ch, rate))
}

fn mp3(d: &[u8], max: usize) -> Result<(Vec<Vec<f32>>, u32), String> {
    const WINDOW: usize = 1 << 18;
    let mut pos = id3_len(d);
    let mut dec = nanomp3::Decoder::new();
    let mut pcm = vec![0.0f32; nanomp3::MAX_SAMPLES_PER_FRAME];
    let (mut rate, mut nch) = (0u32, 0usize);
    let mut ch: Vec<Vec<f32>> = Vec::new();
    while pos < d.len() {
        let end = pos.saturating_add(WINDOW).min(d.len());
        let (used, info) = dec.decode(&d[pos..end], &mut pcm);
        if used == 0 {
            break;
        }
        pos += used;
        let Some(info) = info else { continue };
        let c = info.channels.num() as usize;
        if nch == 0 {
            nch = c;
            rate = info.sample_rate;
            ch = vec![Vec::new(); c.min(2)];
        }
        let n = info.samples_produced.min(pcm.len() / c.max(1));
        for i in 0..n {
            for (k, out) in ch.iter_mut().enumerate() {
                out.push(pcm[i * c + k.min(c - 1)]);
            }
        }
        if ch[0].len() >= max {
            break;
        }
    }
    if ch.is_empty() {
        return Err("MP3: no audio frames".into());
    }
    Ok((ch, rate))
}

fn be16(d: &[u8], i: usize) -> usize {
    d.get(i..i + 2)
        .map(|b| u16::from_be_bytes([b[0], b[1]]) as usize)
        .unwrap_or(0)
}

fn be32(d: &[u8], i: usize) -> usize {
    d.get(i..i + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .unwrap_or(0)
}

/// The AIFF rate: an 80-bit extended float.
fn extended(b: &[u8]) -> f64 {
    let exp = (u16::from_be_bytes([b[0], b[1]]) & 0x7fff) as i32;
    let mant = u64::from_be_bytes([b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9]]);
    if exp == 0 && mant == 0 {
        return 0.0;
    }
    mant as f64 * 2f64.powi(exp - 16383 - 63)
}

fn aiff(d: &[u8], max: usize) -> Result<(Vec<Vec<f32>>, u32), String> {
    let aifc = &d[8..12] == b"AIFC";
    if !aifc && &d[8..12] != b"AIFF" {
        return Err("not an AIFF file".into());
    }
    let mut comm = None;
    let mut ssnd: Option<&[u8]> = None;
    let mut p = 12;
    while p + 8 <= d.len() {
        let id = &d[p..p + 4];
        let size = be32(d, p + 4);
        let start = p + 8;
        let body = &d[start..start.saturating_add(size).min(d.len())];
        if id == b"COMM" && body.len() >= 18 {
            let mut comp = *b"NONE";
            if aifc {
                if let Some(c) = body.get(18..22) {
                    comp.copy_from_slice(c);
                }
            }
            comm = Some((
                be16(body, 0),
                be32(body, 2),
                be16(body, 6),
                extended(&body[8..18]),
                comp,
            ));
        } else if id == b"SSND" {
            let off = be32(body, 0);
            ssnd = Some(body.get(8usize.saturating_add(off)..).unwrap_or(&[]));
        }
        p = start.saturating_add(size).saturating_add(size & 1);
    }
    let (nch, frames, bits, rate, comp) = comm.ok_or("AIFF without a format")?;
    let data = ssnd.ok_or("AIFF without data")?;
    if nch == 0 || !(1..=32).contains(&bits) {
        return Err("unsupported AIFF".into());
    }
    let (bytes, le, float) = match &comp {
        b"NONE" | b"twos" => (bits.div_ceil(8), false, false),
        b"sowt" => (bits.div_ceil(8), true, false),
        b"fl32" | b"FL32" => (4, false, true),
        _ => return Err("unsupported AIFC compression".into()),
    };
    let frame = bytes * nch;
    let n = frames.min(data.len() / frame).min(max);
    let keep = nch.min(2);
    let mut ch = vec![Vec::with_capacity(n); keep];
    for f in 0..n {
        for (c, out) in ch.iter_mut().enumerate() {
            let s = &data[f * frame + c * bytes..f * frame + (c + 1) * bytes];
            let v = if float {
                f32::from_be_bytes([s[0], s[1], s[2], s[3]]) as f64
            } else {
                let mut acc = 0u32;
                for k in 0..bytes {
                    let b = if le { s[bytes - 1 - k] } else { s[k] };
                    acc |= (b as u32) << (24 - 8 * k);
                }
                acc as i32 as f64 / 2_147_483_648.0
            };
            out.push(v as f32);
        }
    }
    Ok((ch, rate.round() as u32))
}

/// A 16-bit big-endian AIFF file (tests and tools).
pub fn write_aiff(rate: u32, ch: &[Vec<f32>]) -> Vec<u8> {
    let nch = ch.len().max(1);
    let n = ch.iter().map(|c| c.len()).min().unwrap_or(0);
    let mut comm = Vec::new();
    comm.extend_from_slice(&(nch as u16).to_be_bytes());
    comm.extend_from_slice(&(n as u32).to_be_bytes());
    comm.extend_from_slice(&16u16.to_be_bytes());
    // The rate as an 80-bit extended float.
    let r = rate.max(1) as u64;
    let lz = r.leading_zeros();
    let exp = 16383 + 63 - lz as u16;
    comm.extend_from_slice(&exp.to_be_bytes());
    comm.extend_from_slice(&(r << lz).to_be_bytes());
    let mut ssnd = vec![0u8; 8];
    for i in 0..n {
        for c in ch {
            let v = (c[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
            ssnd.extend_from_slice(&v.to_be_bytes());
        }
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"FORM");
    out.extend_from_slice(&((4 + 8 + comm.len() + 8 + ssnd.len()) as u32).to_be_bytes());
    out.extend_from_slice(b"AIFF");
    out.extend_from_slice(b"COMM");
    out.extend_from_slice(&(comm.len() as u32).to_be_bytes());
    out.extend_from_slice(&comm);
    out.extend_from_slice(b"SSND");
    out.extend_from_slice(&(ssnd.len() as u32).to_be_bytes());
    out.extend_from_slice(&ssnd);
    out
}

#[cfg(test)]
mod limit_tests {
    use super::*;

    fn tone(n: usize) -> Vec<Vec<f32>> {
        let c: Vec<f32> = (0..n).map(|i| ((i % 97) as f32 / 97.0) - 0.5).collect();
        vec![c.clone(), c]
    }

    #[test]
    fn a_limit_reads_that_many_frames_and_no_more() {
        let wav = crate::wav::write(48_000, 32, true, &tone(10_000));
        let (all, rate) = decode_bytes_limit(&wav, "wav", LONG_FRAMES).unwrap();
        assert_eq!((all[0].len(), all.len(), rate), (10_000, 2, 48_000));
        let (cut, _) = decode_bytes_limit(&wav, "wav", 4_000).unwrap();
        assert_eq!(cut[0].len(), 4_000);
        assert_eq!(&cut[1][..], &all[1][..4_000]);
        let aiff = write_aiff(48_000, &tone(10_000));
        assert_eq!(
            decode_bytes_limit(&aiff, "aiff", 2_500).unwrap().0[0].len(),
            2_500
        );
    }
}

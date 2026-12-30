//! WAV files for kits: the header alone (where the frames are, so the
//! streamer can read any range later), whole files, and ranges of frames.
//! PCM 16, 24 and 32 bit, float 32 and 64 bit, plain or
//! WAVE_FORMAT_EXTENSIBLE, any number of channels (all kept). FLAC files
//! share the header type (`flac` is set) and decode in `flac.rs`.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::FileExt;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Pcm8,
    Pcm16,
    Pcm24,
    Pcm32,
    Float32,
    Float64,
}

impl Format {
    pub fn bytes(self) -> usize {
        match self {
            Format::Pcm8 => 1,
            Format::Pcm16 => 2,
            Format::Pcm24 => 3,
            Format::Pcm32 | Format::Float32 => 4,
            Format::Float64 => 8,
        }
    }

    /// One sample from its little-endian bytes.
    #[inline]
    pub fn decode(self, b: &[u8]) -> f32 {
        let v = match self {
            Format::Pcm8 => (b[0] as f32 - 128.0) / 128.0,
            Format::Pcm16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
            Format::Pcm24 => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
            Format::Pcm32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
            Format::Float32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            Format::Float64 => {
                f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32
            }
        };
        if v.is_finite() {
            v
        } else {
            0.0
        }
    }
}

/// Where a WAV file keeps its frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub rate: u32,
    pub channels: usize,
    pub format: Format,
    /// Byte offset of the first frame.
    pub data_offset: u64,
    pub frames: usize,
    /// FLAC (its bits per sample) rather than WAV.
    pub flac: Option<u8>,
}

impl Header {
    pub fn frame_bytes(&self) -> usize {
        self.format.bytes() * self.channels
    }
}

fn u16_at(d: &[u8], i: usize) -> Option<u16> {
    d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(d: &[u8], i: usize) -> Option<u32> {
    d.get(i..i + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn format_of(tag: u16, bits: usize) -> Result<Format, String> {
    Ok(match (tag, bits) {
        (1, 8) => Format::Pcm8,
        (1, 16) => Format::Pcm16,
        (1, 24) => Format::Pcm24,
        (1, 32) => Format::Pcm32,
        (3, 32) => Format::Float32,
        (3, 64) => Format::Float64,
        _ => return Err(format!("unsupported WAV ({bits} bit, format {tag})")),
    })
}

/// Read the header of an open file (seeks through the chunks).
pub fn read_header(f: &mut File) -> Result<Header, String> {
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut riff = [0u8; 12];
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    f.read_exact(&mut riff).map_err(|_| "not a WAV file")?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let mut pos = 12u64;
    let mut fmt: Option<(u16, usize, u32, usize)> = None;
    while pos + 8 <= len {
        let mut ch = [0u8; 8];
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        if f.read_exact(&mut ch).is_err() {
            break;
        }
        let size = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) as u64;
        let body = pos + 8;
        if &ch[0..4] == b"fmt " {
            let mut b = vec![0u8; size.min(64) as usize];
            f.read_exact(&mut b).map_err(|_| "broken WAV format")?;
            let mut tag = u16_at(&b, 0).ok_or("broken WAV format")?;
            let chans = u16_at(&b, 2).ok_or("broken WAV format")? as usize;
            let rate = u32_at(&b, 4).ok_or("broken WAV format")?;
            let bits = u16_at(&b, 14).ok_or("broken WAV format")? as usize;
            if tag == 0xfffe {
                tag = u16_at(&b, 24).ok_or("broken WAV format")?;
            }
            fmt = Some((tag, chans, rate, bits));
        } else if &ch[0..4] == b"data" {
            let (tag, chans, rate, bits) = fmt.ok_or("WAV without a format")?;
            if chans == 0 || !(8000..=768_000).contains(&rate) {
                return Err("unsupported WAV".into());
            }
            let format = format_of(tag, bits)?;
            // Some writers leave the size at 0 or too large: trust the file.
            let avail = len.saturating_sub(body);
            let size = if size == 0 || size > avail {
                avail
            } else {
                size
            };
            let frames = size as usize / (format.bytes() * chans);
            if frames == 0 {
                return Err("the WAV is empty".into());
            }
            return Ok(Header {
                rate,
                channels: chans,
                format,
                data_offset: body,
                frames,
                flac: None,
            });
        }
        pos = body + size + (size & 1);
    }
    Err("WAV without data".into())
}

/// What a WAV file's `smpl` chunk says: the unity note, its fine tuning
/// in cents, and the first loop (frames, end exclusive).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Smpl {
    pub note: Option<u8>,
    pub cents: f32,
    pub looped: Option<(u64, u64)>,
}

/// Read the `smpl` chunk of a WAV file, walking the chunks with seeks (the
/// audio is not read). None for FLAC files and WAV files without one.
pub fn read_smpl(path: &Path) -> Option<Smpl> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut riff = [0u8; 12];
    f.read_exact(&mut riff).ok()?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12u64;
    while pos + 8 <= len {
        let mut ch = [0u8; 8];
        f.seek(SeekFrom::Start(pos)).ok()?;
        f.read_exact(&mut ch).ok()?;
        let size = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) as u64;
        if &ch[0..4] == b"smpl" {
            let mut b = vec![0u8; size.min(36 + 24 * 4) as usize];
            f.read_exact(&mut b).ok()?;
            let note = u32_at(&b, 12).filter(|n| *n <= 127).map(|n| n as u8);
            let frac = u32_at(&b, 16).unwrap_or(0);
            let cents = (frac as f64 / 4_294_967_296.0 * 100.0) as f32;
            let loops = u32_at(&b, 28).unwrap_or(0);
            let mut looped = None;
            if loops > 0 {
                // The first loop: type at +4, start at +8, last frame at +12.
                if let (Some(a), Some(e)) = (u32_at(&b, 36 + 8), u32_at(&b, 36 + 12)) {
                    if e >= a {
                        looped = Some((a as u64, e as u64 + 1));
                    }
                }
            }
            return Some(Smpl {
                note,
                cents,
                looped,
            });
        }
        pos = pos + 8 + size + (size & 1);
    }
    None
}

/// The header of a WAV or FLAC file (by its first bytes).
pub fn header_of(path: &Path) -> Result<Header, String> {
    let mut f = File::open(path).map_err(|e| format!("{}: {e}", short_name(path)))?;
    if super::flac::is_flac(&mut f) {
        return super::flac::read_header(&mut f);
    }
    read_header(&mut f)
}

fn short_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Read `count` frames from `start` and pass each wanted channel's
/// samples to `out(channel_index_in_wanted, frame, value)`. Frames past
/// the end are not visited. `buf` is scratch (reused, grows as needed).
pub fn read_frames(
    f: &File,
    h: &Header,
    start: usize,
    count: usize,
    wanted: &[usize],
    buf: &mut Vec<u8>,
    mut out: impl FnMut(usize, usize, f32),
) -> std::io::Result<usize> {
    if start >= h.frames {
        return Ok(0);
    }
    let count = count.min(h.frames - start);
    let fb = h.frame_bytes();
    let bytes = count * fb;
    if buf.len() < bytes {
        buf.resize(bytes, 0);
    }
    let off = h.data_offset + (start * fb) as u64;
    let mut got = 0;
    while got < bytes {
        match f.read_at(&mut buf[got..bytes], off + got as u64) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let frames = got / fb;
    let sb = h.format.bytes();
    for fr in 0..frames {
        let base = fr * fb;
        for (k, &c) in wanted.iter().enumerate() {
            if c < h.channels {
                let at = base + c * sb;
                out(k, fr, h.format.decode(&buf[at..at + sb]));
            }
        }
    }
    Ok(frames)
}

/// A WAV file in memory (tests, fixtures).
pub fn write(rate: u32, bits: u16, float: bool, channels: &[Vec<f32>]) -> Vec<u8> {
    let ch = channels.len() as u16;
    let frames = channels[0].len();
    let bytes = (bits / 8) as usize;
    let mut data = Vec::with_capacity(frames * ch as usize * bytes);
    for f in 0..frames {
        for c in channels {
            let v = c[f];
            match (float, bits) {
                (true, 32) => data.extend_from_slice(&v.to_le_bytes()),
                (false, 16) => data.extend_from_slice(
                    &((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes(),
                ),
                (false, 24) => {
                    let i = (v.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32;
                    data.extend_from_slice(&i.to_le_bytes()[..3]);
                }
                (false, 32) => data.extend_from_slice(
                    &((v.clamp(-1.0, 1.0) as f64 * 2_147_483_647.0).round() as i32).to_le_bytes(),
                ),
                _ => panic!("unsupported"),
            }
        }
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data.len()) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&(if float { 3u16 } else { 1 }).to_le_bytes());
    out.extend_from_slice(&ch.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * ch as u32 * bytes as u32).to_le_bytes());
    out.extend_from_slice(&(ch * bytes as u16).to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_headers_and_ranges_of_every_format() {
        let dir = std::env::temp_dir().join(format!("niruaudio-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a: Vec<f32> = (0..300).map(|i| ((i as f32) * 0.05).sin() * 0.8).collect();
        let b: Vec<f32> = a.iter().map(|v| -v * 0.5).collect();
        let c: Vec<f32> = a.iter().map(|v| v * 0.25).collect();
        for (bits, float, tol) in [
            (16u16, false, 1e-4f32),
            (24, false, 1e-6),
            (32, false, 1e-8),
            (32, true, 0.0),
        ] {
            let p = dir.join(format!("t{bits}{float}.wav"));
            std::fs::write(
                &p,
                write(44100, bits, float, &[a.clone(), b.clone(), c.clone()]),
            )
            .unwrap();
            let h = header_of(&p).unwrap();
            assert_eq!((h.rate, h.channels, h.frames), (44100, 3, 300));
            let f = File::open(&p).unwrap();
            let mut got = vec![vec![0.0f32; 50]; 2];
            let mut buf = Vec::new();
            let n = read_frames(&f, &h, 100, 50, &[2, 0], &mut buf, |k, fr, v| {
                got[k][fr] = v
            })
            .unwrap();
            assert_eq!(n, 50);
            for i in 0..50 {
                assert!((got[0][i] - c[100 + i]).abs() <= tol, "{bits}");
                assert!((got[1][i] - a[100 + i]).abs() <= tol, "{bits}");
            }
            // Past the end: only what is there.
            let n = read_frames(&f, &h, 280, 50, &[0], &mut buf, |_, _, _| {}).unwrap();
            assert_eq!(n, 20);
        }
        // A smpl chunk after the data: unity note 57 + 25 cents, a loop.
        let mut w = write(48000, 16, false, std::slice::from_ref(&a));
        let mut body = vec![0u8; 36 + 24];
        body[12..16].copy_from_slice(&57u32.to_le_bytes());
        body[16..20].copy_from_slice(&(1u32 << 30).to_le_bytes());
        body[28..32].copy_from_slice(&1u32.to_le_bytes());
        body[44..48].copy_from_slice(&100u32.to_le_bytes());
        body[48..52].copy_from_slice(&199u32.to_le_bytes());
        w.extend_from_slice(b"smpl");
        w.extend_from_slice(&(body.len() as u32).to_le_bytes());
        w.extend_from_slice(&body);
        let riff = (w.len() - 8) as u32;
        w[4..8].copy_from_slice(&riff.to_le_bytes());
        std::fs::write(dir.join("smpl.wav"), &w).unwrap();
        let s = read_smpl(&dir.join("smpl.wav")).unwrap();
        assert_eq!((s.note, s.looped), (Some(57), Some((100, 200))));
        assert!((s.cents - 25.0).abs() < 0.01);
        assert_eq!(header_of(&dir.join("smpl.wav")).unwrap().frames, 300);
        assert!(read_smpl(&dir.join("t16false.wav")).is_none());
        std::fs::write(dir.join("bad.wav"), b"RIFF....WAVEjunk").unwrap();
        assert!(header_of(&dir.join("bad.wav")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

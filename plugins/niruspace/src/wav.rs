//! Reading and writing impulse responses as WAV files: PCM 16, 24 and 32
//! bit, float 32 and 64 bit, plain or WAVE_FORMAT_EXTENSIBLE. Mono, stereo
//! and true stereo (four channels: L to L, L to R, R to L, R to R) are kept;
//! of other layouts the first two channels are used.
//! Copied from crates/niruaudio/src/engines/nam/wav.rs and extended (four channels,
//! files on disk).

#[derive(Clone, Debug, PartialEq)]
pub struct Wav {
    pub sample_rate: u32,
    /// One, two or four channels.
    pub channels: Vec<Vec<f32>>,
    /// Channels in the file.
    pub file_channels: usize,
}

fn u16_at(d: &[u8], i: usize) -> Option<u16> {
    d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(d: &[u8], i: usize) -> Option<u32> {
    d.get(i..i + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn parse(d: &[u8]) -> Result<Wav, String> {
    if d.len() < 12 || &d[0..4] != b"RIFF" || &d[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let mut fmt: Option<(u16, usize, u32, usize)> = None;
    let mut data: Option<&[u8]> = None;
    let mut p = 12;
    while p + 8 <= d.len() {
        let id = &d[p..p + 4];
        let size = u32_at(d, p + 4).unwrap_or(0) as usize;
        let body_start = p + 8;
        let body_end = body_start.saturating_add(size).min(d.len());
        let body = &d[body_start..body_end];
        if id == b"fmt " {
            let mut tag = u16_at(body, 0).ok_or("broken WAV format")?;
            let ch = u16_at(body, 2).ok_or("broken WAV format")? as usize;
            let rate = u32_at(body, 4).ok_or("broken WAV format")?;
            let bits = u16_at(body, 14).ok_or("broken WAV format")? as usize;
            if tag == 0xfffe {
                // WAVE_FORMAT_EXTENSIBLE: the real format is the GUID's first two bytes.
                tag = u16_at(body, 24).ok_or("broken WAV format")?;
            }
            fmt = Some((tag, ch, rate, bits));
        } else if id == b"data" {
            data = Some(body);
        }
        p = body_start.saturating_add(size + (size & 1));
    }
    let (tag, ch, rate, bits) = fmt.ok_or("WAV without a format")?;
    let data = data.ok_or("WAV without data")?;
    if ch == 0 || !(8000..=768_000).contains(&rate) {
        return Err("unsupported WAV".into());
    }
    let bytes = bits / 8;
    let frame = bytes * ch;
    if frame == 0 {
        return Err("unsupported WAV".into());
    }
    let read: fn(&[u8]) -> f32 = match (tag, bits) {
        (1, 16) => |b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
        (1, 24) => |b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
        (1, 32) => |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
        (3, 32) => |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        (3, 64) => |b| f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32,
        (1, 8) => |b| (b[0] as f32 - 128.0) / 128.0,
        _ => return Err(format!("unsupported WAV ({bits} bit, format {tag})")),
    };
    let frames = data.len() / frame;
    let keep = if ch == 4 { 4 } else { ch.min(2) };
    let mut channels = vec![Vec::with_capacity(frames); keep];
    for f in 0..frames {
        for (c, out) in channels.iter_mut().enumerate() {
            let at = f * frame + c * bytes;
            let v = read(&data[at..at + bytes]);
            out.push(if v.is_finite() { v } else { 0.0 });
        }
    }
    if frames == 0 {
        return Err("the WAV is empty".into());
    }
    Ok(Wav {
        sample_rate: rate,
        channels,
        file_channels: ch,
    })
}

/// A WAV file in memory: `bits` 16, 24 or 32, `float` for 32-bit float.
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
    fn reads_every_supported_format() {
        let l: Vec<f32> = (0..100).map(|i| ((i as f32) * 0.1).sin() * 0.9).collect();
        let r: Vec<f32> = l.iter().map(|v| -v * 0.5).collect();
        for (bits, float, tol) in [
            (16, false, 1e-4),
            (24, false, 1e-6),
            (32, false, 1e-8),
            (32, true, 0.0),
        ] {
            let w = parse(&write(44100, bits, float, &[l.clone(), r.clone()])).unwrap();
            assert_eq!(w.sample_rate, 44100);
            assert_eq!(w.channels.len(), 2);
            for (a, b) in w.channels[0].iter().zip(&l) {
                assert!((a - b).abs() <= tol as f32, "{bits} {float}");
            }
            for (a, b) in w.channels[1].iter().zip(&r) {
                assert!((a - b).abs() <= tol as f32, "{bits} {float}");
            }
        }
        let quad = parse(&write(
            96000,
            32,
            true,
            &[l.clone(), r.clone(), r.clone(), l.clone()],
        ));
        assert_eq!(quad.unwrap().channels.len(), 4);
        let mono = parse(&write(48000, 24, false, std::slice::from_ref(&l))).unwrap();
        assert_eq!(mono.channels.len(), 1);
        assert!(parse(b"RIFF....WAVEjunk").is_err());
        assert!(parse(b"hello").is_err());
    }
}

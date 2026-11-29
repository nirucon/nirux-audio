//! FLAC kit samples, decoded with `claxon` (pure Rust, Apache-2.0).
//!
//! The header comes from STREAMINFO (read here, so the byte offset of the
//! first frame is exact). Whole files decode from the first frame. Streamed
//! files get a frame index on the loader thread (byte offset and first
//! frame of every FLAC frame, found by decoding the file once with a
//! cursor, so it is exact), and the streamer decodes only the frames a
//! chunk needs. Nothing here runs on the audio thread.
use crate::wav::{Format, Header};
use claxon::frame::FrameReader;
use std::fs::File;
use std::io::{Cursor, Read};
use std::os::unix::fs::FileExt;

/// Where each FLAC frame starts: (byte offset, first frame number).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    pub frames: Vec<(u64, u64)>,
    /// Byte offset after the last frame.
    pub end: u64,
    /// Frames (inter-channel samples) decoded.
    pub total: u64,
}

/// Does the file start with the FLAC magic?
pub fn is_flac(f: &mut File) -> bool {
    let mut m = [0u8; 4];
    f.read_exact_at(&mut m, 0).is_ok() && &m == b"fLaC"
}

/// The header of a FLAC file. `frames` is 0 when STREAMINFO does not know
/// the length (the loader then indexes the file).
pub fn read_header(f: &mut File) -> Result<Header, String> {
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).map_err(|_| "not a FLAC file")?;
    if &magic != b"fLaC" {
        return Err("not a FLAC file".into());
    }
    let mut pos = 4u64;
    let mut info: Option<(u32, usize, u32, u64)> = None;
    loop {
        let mut bh = [0u8; 4];
        f.read_exact_at(&mut bh, pos)
            .map_err(|_| "broken FLAC metadata")?;
        let last = bh[0] & 0x80 != 0;
        let kind = bh[0] & 0x7f;
        let size = u32::from_be_bytes([0, bh[1], bh[2], bh[3]]) as u64;
        if kind == 0 {
            let mut s = [0u8; 34];
            f.read_exact_at(&mut s, pos + 4)
                .map_err(|_| "broken FLAC STREAMINFO")?;
            let rate = (s[10] as u32) << 12 | (s[11] as u32) << 4 | (s[12] as u32) >> 4;
            let chans = ((s[12] >> 1) & 7) as usize + 1;
            let bits = (((s[12] & 1) as u32) << 4 | (s[13] as u32) >> 4) + 1;
            let total = ((s[13] & 0x0f) as u64) << 32
                | u32::from_be_bytes([s[14], s[15], s[16], s[17]]) as u64;
            info = Some((rate, chans, bits, total));
        } else if kind == 127 {
            return Err("broken FLAC metadata".into());
        }
        pos += 4 + size;
        if last || pos >= len {
            break;
        }
    }
    let (rate, channels, bits, total) = info.ok_or("FLAC without STREAMINFO")?;
    if !(8000..=768_000).contains(&rate) || bits > 32 {
        return Err("unsupported FLAC".into());
    }
    let format = match bits {
        0..=8 => Format::Pcm8,
        9..=16 => Format::Pcm16,
        17..=24 => Format::Pcm24,
        _ => Format::Pcm32,
    };
    Ok(Header {
        rate,
        channels,
        format,
        data_offset: pos,
        frames: total as usize,
        flac: Some(bits as u8),
    })
}

fn read_bytes(f: &File, off: u64, end: u64, buf: &mut Vec<u8>) -> std::io::Result<usize> {
    let want = end.saturating_sub(off) as usize;
    if buf.len() < want {
        buf.resize(want, 0);
    }
    let mut got = 0;
    while got < want {
        match f.read_at(&mut buf[got..want], off + got as u64) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
}

/// Decode the whole file once and note where every frame starts (and how
/// many frames it holds).
pub fn index(f: &File, h: &Header) -> Result<Index, String> {
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut bytes = Vec::new();
    let n = read_bytes(f, h.data_offset, len, &mut bytes).map_err(|e| e.to_string())?;
    let mut cur = Cursor::new(&bytes[..n]);
    let mut idx = Index::default();
    let mut time = 0u64;
    let mut buf = Vec::new();
    loop {
        let at = cur.position();
        match FrameReader::new(&mut cur).read_next_or_eof(buf) {
            Ok(Some(block)) => {
                idx.frames.push((h.data_offset + at, time));
                time += block.duration() as u64;
                buf = block.into_buffer();
            }
            Ok(None) => break,
            // A broken or truncated last frame: keep what decoded.
            Err(_) if !idx.frames.is_empty() => break,
            Err(e) => return Err(format!("FLAC: {e}")),
        }
    }
    idx.end = h.data_offset + cur.position();
    idx.total = time;
    Ok(idx)
}

/// Scratch for decoding (bytes and samples), reused between calls.
#[derive(Default)]
pub struct Scratch {
    bytes: Vec<u8>,
    samples: Vec<i32>,
}

/// Decode `count` frames from `start` and pass each wanted channel's
/// samples to `out(channel_index_in_wanted, frame, value)`, like
/// `wav::read_frames`. With an index only the frames needed are read.
#[allow(clippy::too_many_arguments)]
pub fn read_frames(
    f: &File,
    h: &Header,
    idx: Option<&Index>,
    start: usize,
    count: usize,
    wanted: &[usize],
    sc: &mut Scratch,
    mut out: impl FnMut(usize, usize, f32),
) -> Result<usize, String> {
    let bits = h.flac.unwrap_or(16).clamp(1, 32) as i32;
    let scale = 1.0 / (2.0f64).powi(bits - 1);
    let end_want = start as u64 + count as u64;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    // The first frame to decode and the byte range to read.
    let (off, mut time, end) = match idx {
        Some(ix) if !ix.frames.is_empty() => {
            let k = ix
                .frames
                .partition_point(|&(_, t)| t <= start as u64)
                .saturating_sub(1);
            // One frame past the last one needed (its start is the end).
            let e = ix.frames.partition_point(|&(_, t)| t < end_want);
            let end = ix.frames.get(e).map(|&(o, _)| o).unwrap_or(ix.end);
            (ix.frames[k].0, ix.frames[k].1, end)
        }
        _ => (h.data_offset, 0u64, len),
    };
    let n = read_bytes(f, off, end, &mut sc.bytes).map_err(|e| e.to_string())?;
    let mut cur = Cursor::new(&sc.bytes[..n]);
    let mut buf = std::mem::take(&mut sc.samples);
    let mut written = 0usize;
    while time < end_want {
        match FrameReader::new(&mut cur).read_next_or_eof(buf) {
            Ok(Some(block)) => {
                let dur = block.duration() as u64;
                let a = start.max(time as usize);
                let b = (end_want.min(time + dur)) as usize;
                if a < b {
                    for (k, &c) in wanted.iter().enumerate() {
                        if c < block.channels() as usize {
                            let ch = block.channel(c as u32);
                            for fr in a..b {
                                let v = ch[fr - time as usize] as f64 * scale;
                                out(k, fr - start, v as f32);
                            }
                        }
                    }
                    written = written.max(b - start);
                }
                time += dur;
                buf = block.into_buffer();
            }
            Ok(None) => {
                buf = Vec::new();
                break;
            }
            Err(e) => {
                sc.samples = Vec::new();
                if written > 0 {
                    return Ok(written);
                }
                return Err(format!("FLAC: {e}"));
            }
        }
    }
    sc.samples = buf;
    Ok(written)
}

// ------------------------------------------------------------ encoder
//
// A tiny FLAC writer for tests and fixtures: fixed block size, one
// FIXED order-2 subframe per channel with Rice-coded residuals (one
// partition), or VERBATIM. It writes valid FLAC that any decoder reads.

struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn new() -> Bits {
        Bits {
            out: Vec::new(),
            acc: 0,
            n: 0,
        }
    }
    fn put(&mut self, v: u64, bits: u32) {
        for i in (0..bits).rev() {
            self.acc = self.acc << 1 | ((v >> i) & 1);
            self.n += 1;
            if self.n == 8 {
                self.out.push(self.acc as u8);
                self.acc = 0;
                self.n = 0;
            }
        }
    }
    fn align(&mut self) {
        while self.n != 0 {
            self.put(0, 1);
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

fn utf8_num(v: u64, out: &mut Vec<u8>) {
    if v < 0x80 {
        out.push(v as u8);
        return;
    }
    let mut n = 2;
    while v >= 1u64 << (5 * n + 1) {
        n += 1;
    }
    out.push(((0xff00u32 >> n) as u8) | (v >> (6 * (n - 1))) as u8);
    for i in (0..n - 1).rev() {
        out.push(0x80 | ((v >> (6 * i)) & 0x3f) as u8);
    }
}

/// Encode channels of samples in -1..1 as FLAC (`bits` 16 or 24).
/// `verbatim` writes uncompressed subframes (both kinds are tested).
pub fn encode(
    rate: u32,
    bits: u32,
    channels: &[Vec<f32>],
    block: usize,
    verbatim: bool,
) -> Vec<u8> {
    let nch = channels.len();
    let frames = channels[0].len();
    // Full scale is 2^(bits-1), like WAV readers, so a WAV of the same
    // bits decodes to the same floats.
    let full = (1i64 << (bits - 1)) as f64;
    let ints: Vec<Vec<i64>> = channels
        .iter()
        .map(|c| {
            c.iter()
                .map(|v| ((*v as f64 * full).round() as i64).clamp(-(full as i64), full as i64 - 1))
                .collect()
        })
        .collect();
    let mut out = b"fLaC".to_vec();
    // STREAMINFO (last metadata block).
    let mut si = Bits::new();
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
    out.extend_from_slice(&(34u32).to_be_bytes()[1..]);
    out.extend_from_slice(&si.out);
    let mut fnum = 0u64;
    let mut at = 0usize;
    while at < frames {
        let bs = block.min(frames - at);
        let mut hdr = vec![0xff, 0xf8];
        // Block size from the end of the header (16 bit), rate from
        // STREAMINFO, independent channels, sample size by code.
        let ss = match bits {
            16 => 0b100,
            24 => 0b110,
            _ => 0,
        };
        hdr.push(0b0111_0000);
        hdr.push(((nch as u8 - 1) << 4) | (ss << 1));
        utf8_num(fnum, &mut hdr);
        hdr.extend_from_slice(&((bs - 1) as u16).to_be_bytes());
        hdr.push(crc8(&hdr));
        let mut b = Bits::new();
        b.out = hdr;
        for ch in &ints {
            let x = &ch[at..at + bs];
            if verbatim || bs < 3 {
                b.put(0, 1);
                b.put(0b000001, 6);
                b.put(0, 1);
                for &v in x {
                    b.put(v as u64 & ((1 << bits) - 1), bits);
                }
                continue;
            }
            // FIXED order 2.
            b.put(0, 1);
            b.put(0b001010, 6);
            b.put(0, 1);
            for &v in &x[..2] {
                b.put(v as u64 & ((1 << bits) - 1), bits);
            }
            let res: Vec<i64> = (2..bs).map(|i| x[i] - 2 * x[i - 1] + x[i - 2]).collect();
            let zz: Vec<u64> = res
                .iter()
                .map(|&r| {
                    if r >= 0 {
                        (r as u64) << 1
                    } else {
                        ((-r as u64) << 1) - 1
                    }
                })
                .collect();
            let mean = zz.iter().sum::<u64>() / zz.len().max(1) as u64;
            let mut k = 0u32;
            while k < 30 && (1u64 << (k + 1)) <= mean {
                k += 1;
            }
            let rice2 = k > 14;
            b.put(rice2 as u64, 2);
            b.put(0, 4); // partition order 0
            b.put(k as u64, if rice2 { 5 } else { 4 });
            for &u in &zz {
                let q = u >> k;
                for _ in 0..q {
                    b.put(0, 1);
                }
                b.put(1, 1);
                b.put(u & ((1 << k) - 1), k);
            }
        }
        b.align();
        let crc = crc16(&b.out);
        b.out.extend_from_slice(&crc.to_be_bytes());
        out.extend_from_slice(&b.out);
        at += bs;
        fnum += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, f: f32, a: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 * f).sin() * a * (1.0 - i as f32 / n as f32))
            .collect()
    }

    #[test]
    fn decodes_whole_and_indexed_ranges() {
        let dir = std::env::temp_dir().join(format!("nirudrums-flac-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = tone(10_000, 0.031, 0.9);
        let b = tone(10_000, 0.17, 0.4);
        for (bits, verbatim) in [(16u32, false), (24, false), (16, true)] {
            let p = dir.join(format!("t{bits}{verbatim}.flac"));
            std::fs::write(
                &p,
                encode(44100, bits, &[a.clone(), b.clone()], 1152, verbatim),
            )
            .unwrap();
            let mut f = File::open(&p).unwrap();
            assert!(is_flac(&mut f));
            let h = read_header(&mut f).unwrap();
            assert_eq!(
                (h.rate, h.channels, h.frames, h.flac),
                (44100, 2, 10_000, Some(bits as u8))
            );
            let tol = 1.5 / (1u32 << (bits - 1)) as f32;
            // Whole file, both channels.
            let mut sc = Scratch::default();
            let mut got = vec![vec![0.0f32; 10_000]; 2];
            let n = read_frames(&f, &h, None, 0, 10_000, &[0, 1], &mut sc, |k, fr, v| {
                got[k][fr] = v
            })
            .unwrap();
            assert_eq!(n, 10_000);
            for i in 0..10_000 {
                assert!((got[0][i] - a[i]).abs() <= tol, "{bits} {i}");
                assert!((got[1][i] - b[i]).abs() <= tol, "{bits} {i}");
            }
            // A range through the index equals the same range decoded whole.
            let ix = index(&f, &h).unwrap();
            assert_eq!(ix.frames.len(), 10_000usize.div_ceil(1152));
            assert_eq!(ix.frames[3].1, 3 * 1152);
            for (start, count) in [(0usize, 100usize), (1151, 2), (3000, 4096), (9990, 50)] {
                let mut r = vec![9.0f32; count];
                let n = read_frames(
                    &f,
                    &h,
                    Some(&ix),
                    start,
                    count,
                    &[1],
                    &mut sc,
                    |_, fr, v| r[fr] = v,
                )
                .unwrap();
                assert_eq!(n, count.min(10_000 - start));
                for i in 0..n {
                    assert_eq!(r[i], got[1][start + i], "{start}+{i}");
                }
            }
        }
        std::fs::write(dir.join("bad.flac"), b"fLaC\x80\x00\x00\x02xx").unwrap();
        assert!(read_header(&mut File::open(dir.join("bad.flac")).unwrap()).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

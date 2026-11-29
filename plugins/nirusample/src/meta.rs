//! WAV files with sampler metadata: writing 24-bit PCM with a name,
//! category, tags, root note, tempo and loop, reading the same back (also
//! from files written by other tools) and rewriting it in place.
//!
//! Chunk order written: `fmt `, `LIST`/`INFO` (INAM name, IGNR category,
//! IKEY tags joined with "; ", ISFT "NIRUSAMPLE"), `smpl` (when there is a
//! root note or a loop), `acid` (when there is a root note, a tempo, a
//! beat count or a loop), then `data`. INFO comes before the audio so REAPER's Media
//! Explorer finds it without reading the whole file.
//!
//! Loop points are frames, the end exclusive (`smpl` stores the last frame
//! of the loop, so the file holds `end - 1`). A root note with negative
//! cents is stored in `smpl` as the note below with a positive pitch
//! fraction, as the format asks; `acid` keeps the note itself, which lets
//! the reader give back the same root and cents.
use crate::audio::Audio;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// The software name written to ISFT.
pub const SOFTWARE: &str = "NIRUSAMPLE";
/// Chunks larger than this are skipped when reading metadata from a file.
const SMALL_CHUNK: u64 = 1 << 20;

/// What NIRUSAMPLE keeps about a sample besides its audio.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub name: String,
    /// One of `library::CATEGORIES` ideally.
    pub category: String,
    pub tags: Vec<String>,
    /// MIDI root note.
    pub root: Option<u8>,
    /// Fine tune of the root, -50..50 cents.
    pub cents: f32,
    pub bpm: Option<f32>,
    /// Loop length in beats.
    pub beats: Option<u32>,
    /// Loop start and end in frames (end exclusive).
    pub loop_points: Option<(u32, u32)>,
}

/// The format of a WAV file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub frames: u64,
}

fn u16_at(d: &[u8], i: usize) -> Option<u16> {
    d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(d: &[u8], i: usize) -> Option<u32> {
    d.get(i..i + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn f32_at(d: &[u8], i: usize) -> Option<f32> {
    u32_at(d, i).map(f32::from_bits)
}

/// Append a chunk (padded to an even length).
fn chunk(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    if body.len() & 1 == 1 {
        out.push(0);
    }
}

/// The body of the LIST/INFO chunk.
fn info_body(meta: &Meta) -> Vec<u8> {
    let tags = meta
        .tags
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    let mut out = b"INFO".to_vec();
    for (id, text) in [
        (b"INAM", meta.name.trim()),
        (b"IGNR", meta.category.trim()),
        (b"IKEY", tags.as_str()),
        (b"ISFT", SOFTWARE),
    ] {
        if text.is_empty() {
            continue;
        }
        // INFO strings end with a zero byte.
        let mut s = text.as_bytes().to_vec();
        s.push(0);
        chunk(&mut out, id, &s);
    }
    out
}

/// The `smpl` body: unity note and pitch fraction, one forward loop.
fn smpl_body(meta: &Meta, rate: u32) -> Option<Vec<u8>> {
    if meta.root.is_none() && meta.loop_points.is_none() {
        return None;
    }
    let (note, fraction) = match meta.root {
        Some(r) => {
            let cents = if meta.cents.is_finite() {
                meta.cents.clamp(-50.0, 50.0)
            } else {
                0.0
            };
            if cents < 0.0 && r > 0 {
                (r as u32 - 1, cents_to_fraction(100.0 + cents))
            } else {
                (r as u32, cents_to_fraction(cents.max(0.0)))
            }
        }
        None => (60, 0),
    };
    let lp = meta.loop_points.filter(|(s, e)| e > s);
    let mut b = Vec::with_capacity(60);
    b.extend_from_slice(&0u32.to_le_bytes()); // manufacturer
    b.extend_from_slice(&0u32.to_le_bytes()); // product
    b.extend_from_slice(&(1_000_000_000 / rate.max(1)).to_le_bytes()); // sample period, ns
    b.extend_from_slice(&note.to_le_bytes());
    b.extend_from_slice(&fraction.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // SMPTE format
    b.extend_from_slice(&0u32.to_le_bytes()); // SMPTE offset
    b.extend_from_slice(&(lp.is_some() as u32).to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // sampler data
    if let Some((s, e)) = lp {
        b.extend_from_slice(&0u32.to_le_bytes()); // cue point id
        b.extend_from_slice(&0u32.to_le_bytes()); // forward
        b.extend_from_slice(&s.to_le_bytes());
        b.extend_from_slice(&(e - 1).to_le_bytes()); // the last frame
        b.extend_from_slice(&0u32.to_le_bytes()); // fraction
        b.extend_from_slice(&0u32.to_le_bytes()); // play count: forever
    }
    Some(b)
}

fn cents_to_fraction(cents: f32) -> u32 {
    ((cents as f64 / 100.0) * 4_294_967_296.0)
        .round()
        .clamp(0.0, u32::MAX as f64) as u32
}

fn fraction_to_cents(f: u32) -> f32 {
    (f as f64 / 4_294_967_296.0 * 100.0) as f32
}

const ACID_ONE_SHOT: u32 = 0x01;
const ACID_ROOT: u32 = 0x02;
const ACID_STRETCH: u32 = 0x04;

/// The `acid` body: flags, root note, beats, 4/4, tempo.
fn acid_body(meta: &Meta) -> Option<Vec<u8>> {
    let bpm = meta.bpm.filter(|b| b.is_finite() && *b > 0.0);
    if meta.root.is_none() && bpm.is_none() && meta.beats.is_none() && meta.loop_points.is_none() {
        return None;
    }
    let one_shot = meta.loop_points.is_none() && meta.beats.is_none();
    let mut flags = if one_shot {
        ACID_ONE_SHOT
    } else {
        ACID_STRETCH
    };
    if meta.root.is_some() {
        flags |= ACID_ROOT;
    }
    let mut b = Vec::with_capacity(24);
    b.extend_from_slice(&flags.to_le_bytes());
    b.extend_from_slice(&(meta.root.unwrap_or(60) as u16).to_le_bytes());
    b.extend_from_slice(&0x8000u16.to_le_bytes());
    b.extend_from_slice(&0f32.to_le_bytes());
    b.extend_from_slice(&meta.beats.unwrap_or(0).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes()); // meter denominator
    b.extend_from_slice(&4u16.to_le_bytes()); // meter numerator
    b.extend_from_slice(&bpm.unwrap_or(0.0).to_le_bytes());
    Some(b)
}

/// LIST, smpl and acid as chunk bytes.
fn meta_chunks(meta: &Meta, rate: u32) -> Vec<u8> {
    let mut out = Vec::new();
    chunk(&mut out, b"LIST", &info_body(meta));
    if let Some(b) = smpl_body(meta, rate) {
        chunk(&mut out, b"smpl", &b);
    }
    if let Some(b) = acid_body(meta) {
        chunk(&mut out, b"acid", &b);
    }
    out
}

/// 24-bit PCM WAV with the metadata chunks (plain rounding, clipped to the
/// 24-bit range, no dither).
pub fn write_wav24(a: &Audio, meta: &Meta) -> Vec<u8> {
    let rate = a.rate.round().max(1.0) as u32;
    let ch = a.channels().max(1) as u16;
    let frames = a.len();
    let mut data = Vec::with_capacity(frames * ch as usize * 3);
    for f in 0..frames {
        for c in &a.ch {
            let v = c.get(f).copied().unwrap_or(0.0);
            let v = if v.is_finite() { v as f64 } else { 0.0 };
            let i = (v * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
            data.extend_from_slice(&i.to_le_bytes()[..3]);
        }
    }
    let mut fmt = Vec::with_capacity(16);
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&ch.to_le_bytes());
    fmt.extend_from_slice(&rate.to_le_bytes());
    fmt.extend_from_slice(&(rate * ch as u32 * 3).to_le_bytes());
    fmt.extend_from_slice(&(ch * 3).to_le_bytes());
    fmt.extend_from_slice(&24u16.to_le_bytes());
    let mut out = Vec::with_capacity(data.len() + 256);
    out.extend_from_slice(b"RIFF\0\0\0\0WAVE");
    chunk(&mut out, b"fmt ", &fmt);
    out.extend_from_slice(&meta_chunks(meta, rate));
    chunk(&mut out, b"data", &data);
    let size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    out
}

/// What the metadata chunks of a file hold, before root and cents are
/// worked out.
#[derive(Default)]
struct Reader {
    meta: Meta,
    /// Unity note and pitch fraction in cents (0..100).
    smpl: Option<(u32, f32)>,
    /// Flags, root note.
    acid: Option<(u32, u16)>,
    /// Channels, rate, bits, block size.
    fmt: Option<(u16, u32, u16, u16)>,
}

fn text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_string()
}

impl Reader {
    fn chunk(&mut self, id: &[u8], body: &[u8]) {
        match id {
            b"fmt " => {
                if let (Some(ch), Some(rate), Some(block), Some(bits)) = (
                    u16_at(body, 2),
                    u32_at(body, 4),
                    u16_at(body, 12),
                    u16_at(body, 14),
                ) {
                    self.fmt = Some((ch, rate, bits, block));
                }
            }
            b"LIST" if body.get(0..4) == Some(b"INFO") => self.info(&body[4..]),
            b"smpl" => {
                if let (Some(note), Some(frac)) = (u32_at(body, 12), u32_at(body, 16)) {
                    if note <= 127 {
                        self.smpl = Some((note, fraction_to_cents(frac)));
                    }
                }
                let loops = u32_at(body, 28).unwrap_or(0);
                if loops > 0 {
                    if let (Some(s), Some(e)) = (u32_at(body, 36 + 8), u32_at(body, 36 + 12)) {
                        if e >= s && e < u32::MAX {
                            self.meta.loop_points = Some((s, e + 1));
                        }
                    }
                }
            }
            b"acid" => {
                if let (Some(flags), Some(root)) = (u32_at(body, 0), u16_at(body, 4)) {
                    self.acid = Some((flags, root));
                    if let Some(beats) = u32_at(body, 12).filter(|&b| b > 0) {
                        self.meta.beats = Some(beats);
                    }
                    if let Some(t) = f32_at(body, 20).filter(|t| t.is_finite() && *t > 0.0) {
                        self.meta.bpm = Some(t);
                    }
                }
            }
            _ => {}
        }
    }

    fn info(&mut self, d: &[u8]) {
        let mut p = 0;
        while p + 8 <= d.len() {
            let id = &d[p..p + 4];
            let size = u32_at(d, p + 4).unwrap_or(0) as usize;
            let start = p + 8;
            let end = start.saturating_add(size).min(d.len());
            let s = text(&d[start..end]);
            match id {
                b"INAM" => self.meta.name = s,
                b"IGNR" => self.meta.category = s,
                b"IKEY" => {
                    self.meta.tags = s
                        .split([';', ','])
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect()
                }
                _ => {}
            }
            p = start.saturating_add(size).saturating_add(size & 1);
        }
    }

    fn finish(mut self) -> Meta {
        let acid_root = self
            .acid
            .filter(|(flags, root)| flags & ACID_ROOT != 0 && *root <= 127)
            .map(|(_, r)| r as u32);
        let (root, cents) = match (acid_root, self.smpl, self.acid) {
            (Some(r), Some((n, c)), _) if n == r => (Some(r), c),
            (Some(r), Some((n, c)), _) if n + 1 == r => (Some(r), c - 100.0),
            (Some(r), _, _) => (Some(r), 0.0),
            // An acid chunk without a root: the smpl note is only a default.
            (None, _, Some(_)) => (None, 0.0),
            (None, Some((n, c)), None) if c > 50.0 && n < 127 => (Some(n + 1), c - 100.0),
            (None, Some((n, c)), None) => (Some(n), c),
            (None, None, None) => (None, 0.0),
        };
        self.meta.root = root.map(|r| r as u8);
        self.meta.cents = cents;
        self.meta
    }
}

/// Metadata of WAV bytes (anything missing stays default).
pub fn read_meta(bytes: &[u8]) -> Meta {
    let d = bytes;
    if d.len() < 12 || &d[0..4] != b"RIFF" || &d[8..12] != b"WAVE" {
        return Meta::default();
    }
    let mut r = Reader::default();
    let mut p = 12usize;
    while p + 8 <= d.len() {
        let id = &d[p..p + 4];
        let size = u32_at(d, p + 4).unwrap_or(0) as usize;
        let start = p + 8;
        let end = start.saturating_add(size).min(d.len());
        r.chunk(id, &d[start..end]);
        p = start.saturating_add(size).saturating_add(size & 1);
    }
    r.finish()
}

fn invalid(m: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m.to_string())
}

/// One chunk of a file: id, where its body starts, its size (cut to the file).
struct Chunk {
    id: [u8; 4],
    start: u64,
    size: u64,
}

/// The chunks of a WAV file, reading only their headers.
fn chunks(f: &mut File) -> io::Result<Vec<Chunk>> {
    let len = f.metadata()?.len();
    let mut head = [0u8; 12];
    f.seek(SeekFrom::Start(0))?;
    f.read_exact(&mut head)
        .map_err(|_| invalid("not a WAV file"))?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return Err(invalid("not a WAV file"));
    }
    let mut out = Vec::new();
    let mut pos = 12u64;
    while pos + 8 <= len && out.len() < 1000 {
        f.seek(SeekFrom::Start(pos))?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h)?;
        let size = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as u64;
        let start = pos + 8;
        out.push(Chunk {
            id: [h[0], h[1], h[2], h[3]],
            start,
            size: size.min(len - start),
        });
        pos = start + size + (size & 1);
    }
    Ok(out)
}

fn read_body(f: &mut File, c: &Chunk) -> io::Result<Vec<u8>> {
    f.seek(SeekFrom::Start(c.start))?;
    let mut b = vec![0u8; c.size as usize];
    f.read_exact(&mut b)?;
    Ok(b)
}

/// Metadata and format of a WAV file, reading only the chunk headers and
/// the small chunks (the audio is skipped; INFO may follow it).
pub fn read_meta_file(path: &Path) -> io::Result<(Meta, Info)> {
    let mut f = File::open(path)?;
    let list = chunks(&mut f)?;
    let mut r = Reader::default();
    let mut data = None;
    for c in &list {
        match &c.id {
            b"data" => data = Some(c.size),
            b"fmt " | b"LIST" | b"smpl" | b"acid" if c.size <= SMALL_CHUNK => {
                let b = read_body(&mut f, c)?;
                r.chunk(&c.id, &b);
            }
            _ => {}
        }
    }
    let (channels, rate, bits, block) = r.fmt.ok_or_else(|| invalid("WAV without a format"))?;
    let data = data.ok_or_else(|| invalid("WAV without data"))?;
    let info = Info {
        rate,
        channels,
        bits,
        frames: if block == 0 { 0 } else { data / block as u64 },
    };
    Ok((r.finish(), info))
}

/// Rewrite the metadata chunks of a WAV file in place: the format and the
/// audio bytes stay as they are, LIST/INFO, smpl and acid are replaced,
/// other chunks are kept in their order. Written to a temporary file in the
/// same folder, then renamed over the original.
pub fn update_meta_file(path: &Path, meta: &Meta) -> io::Result<()> {
    let mut src = File::open(path)?;
    let list = chunks(&mut src)?;
    let fmt = list
        .iter()
        .find(|c| &c.id == b"fmt ")
        .filter(|c| c.size <= SMALL_CHUNK)
        .ok_or_else(|| invalid("WAV without a format"))?;
    let fmt_body = read_body(&mut src, fmt)?;
    let rate = u32_at(&fmt_body, 4).ok_or_else(|| invalid("broken WAV format"))?;
    let data_at = list
        .iter()
        .position(|c| &c.id == b"data")
        .ok_or_else(|| invalid("WAV without data"))?;
    // Which chunks are copied: not the ones written anew.
    let mut keep = Vec::new();
    for (i, c) in list.iter().enumerate() {
        let replaced = match &c.id {
            b"fmt " | b"smpl" | b"acid" => true,
            b"LIST" => {
                let mut t = [0u8; 4];
                src.seek(SeekFrom::Start(c.start))?;
                c.size >= 4 && src.read_exact(&mut t).is_ok() && &t == b"INFO"
            }
            b"data" => i != data_at,
            _ => false,
        };
        if !replaced {
            keep.push(i);
        }
    }
    let name = path
        .file_name()
        .ok_or_else(|| invalid("no file name"))?
        .to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.nirusample-{}.tmp", std::process::id()));
    let result = (|| -> io::Result<()> {
        let mut out = io::BufWriter::new(File::create(&tmp)?);
        let mut head = Vec::new();
        head.extend_from_slice(b"RIFF\0\0\0\0WAVE");
        chunk(&mut head, b"fmt ", &fmt_body);
        head.extend_from_slice(&meta_chunks(meta, rate));
        out.write_all(&head)?;
        let mut total = head.len() as u64;
        for &i in &keep {
            let c = &list[i];
            out.write_all(&c.id)?;
            out.write_all(&(c.size as u32).to_le_bytes())?;
            src.seek(SeekFrom::Start(c.start))?;
            let n = io::copy(&mut (&mut src).take(c.size), &mut out)?;
            if n != c.size {
                return Err(invalid("the file changed while it was read"));
            }
            total += 8 + c.size;
            if c.size & 1 == 1 {
                out.write_all(&[0])?;
                total += 1;
            }
        }
        if total - 8 > u32::MAX as u64 {
            return Err(invalid("the WAV would be larger than 4 GB"));
        }
        let mut f = out.into_inner().map_err(|e| e.into_error())?;
        f.seek(SeekFrom::Start(4))?;
        f.write_all(&((total - 8) as u32).to_le_bytes())?;
        f.sync_all()?;
        if let Ok(m) = fs::metadata(path) {
            let _ = fs::set_permissions(&tmp, m.permissions());
        }
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wav;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nirusample-test-{}-meta-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn audio(frames: usize, stereo: bool) -> Audio {
        let l: Vec<f32> = (0..frames).map(|i| (i as f32 * 0.05).sin() * 0.8).collect();
        let mut ch = vec![l.clone()];
        if stereo {
            ch.push(l.iter().map(|v| -v * 0.5).collect());
        }
        Audio::new(48000.0, ch)
    }

    fn full_meta() -> Meta {
        Meta {
            name: "Rusty gate".into(),
            category: "Metal".into(),
            tags: vec!["dark".into(), "scrape".into(), "åska".into()],
            root: Some(57),
            cents: -23.5,
            bpm: Some(92.5),
            beats: Some(8),
            loop_points: Some((100, 900)),
        }
    }

    fn data_bytes(b: &[u8]) -> Vec<u8> {
        let mut p = 12;
        while p + 8 <= b.len() {
            let size = u32_at(b, p + 4).unwrap() as usize;
            if &b[p..p + 4] == b"data" {
                return b[p + 8..p + 8 + size].to_vec();
            }
            p += 8 + size + (size & 1);
        }
        panic!("no data");
    }

    #[test]
    fn audio_round_trips_in_24_bit() {
        for stereo in [false, true] {
            let mut a = audio(1001, stereo);
            a.ch[0][3] = 1.5; // clipped
            a.ch[0][4] = -2.0;
            a.ch[0][5] = f32::NAN;
            let b = write_wav24(&a, &full_meta());
            let w = wav::parse(&b).unwrap();
            assert_eq!(w.sample_rate, 48000);
            assert_eq!(w.channels.len(), a.channels());
            for (c, orig) in w.channels.iter().zip(&a.ch) {
                assert_eq!(c.len(), orig.len());
                for (i, (x, y)) in c.iter().zip(orig).enumerate() {
                    let y = if y.is_finite() {
                        y.clamp(-1.0, 8_388_607.0 / 8_388_608.0)
                    } else {
                        0.0
                    };
                    assert!((x - y).abs() <= 0.6 / 8_388_608.0, "{i}: {x} {y}");
                }
            }
            // RIFF size and chunk order.
            assert_eq!(u32_at(&b, 4).unwrap() as usize, b.len() - 8);
            let order: Vec<&[u8]> = {
                let mut v = Vec::new();
                let mut p = 12;
                while p + 8 <= b.len() {
                    let size = u32_at(&b, p + 4).unwrap() as usize;
                    v.push(&b[p..p + 4]);
                    p += 8 + size + (size & 1);
                }
                v
            };
            assert_eq!(order, [b"fmt ", b"LIST", b"smpl", b"acid", b"data"]);
        }
    }

    #[test]
    fn metadata_round_trips() {
        let a = audio(1000, true);
        let m = full_meta();
        let got = read_meta(&write_wav24(&a, &m));
        assert!((got.cents - m.cents).abs() < 1e-3, "{}", got.cents);
        assert_eq!(
            Meta {
                cents: m.cents,
                ..got
            },
            m
        );
        for cents in [0.0, 12.0, -49.0, 50.0] {
            let m = Meta {
                cents,
                ..full_meta()
            };
            let got = read_meta(&write_wav24(&a, &m));
            assert_eq!(got.root, Some(57));
            assert!((got.cents - cents).abs() < 1e-3, "{cents} {}", got.cents);
        }
        // Only a name: no smpl or acid, nothing invented.
        let m = Meta {
            name: "x".into(),
            ..Meta::default()
        };
        let b = write_wav24(&a, &m);
        assert_eq!(read_meta(&b), m);
        assert!(!b.windows(4).any(|w| w == b"smpl" || w == b"acid"));
        // A loop without a root note keeps the root empty.
        let m = Meta {
            loop_points: Some((0, 10)),
            ..Meta::default()
        };
        assert_eq!(read_meta(&write_wav24(&a, &m)), m);
        // A one-shot with a root.
        let m = Meta {
            root: Some(36),
            ..Meta::default()
        };
        let b = write_wav24(&a, &m);
        assert_eq!(read_meta(&b), m);
        let acid = b.windows(4).position(|w| w == b"acid").unwrap() + 8;
        assert_eq!(u32_at(&b, acid).unwrap() & ACID_ONE_SHOT, ACID_ONE_SHOT);
    }

    #[test]
    fn reads_other_tools_files() {
        // smpl only (no acid), with a pitch fraction above half a semitone.
        let mut b = wav::write(44100, 16, false, &[vec![0.1; 50]]);
        let mut s = vec![0u8; 36];
        s[12..16].copy_from_slice(&62u32.to_le_bytes());
        s[16..20].copy_from_slice(&cents_to_fraction(75.0).to_le_bytes());
        chunk(&mut b, b"smpl", &s);
        let mut info = b"INFO".to_vec();
        chunk(&mut info, b"INAM", b"Take 1"); // no terminator
        chunk(&mut info, b"IKEY", b"Drum, Room;  wet\0");
        chunk(&mut info, b"ICMT", b"a comment\0");
        chunk(&mut b, b"LIST", &info);
        let size = (b.len() - 8) as u32;
        b[4..8].copy_from_slice(&size.to_le_bytes());
        let m = read_meta(&b);
        assert_eq!(m.name, "Take 1");
        assert_eq!(m.tags, ["Drum", "Room", "wet"]);
        assert_eq!(m.root, Some(63));
        assert!((m.cents + 25.0).abs() < 1e-3);
        assert_eq!(m.loop_points, None);
    }

    #[test]
    fn file_with_info_after_data() {
        let dir = tmp("after");
        let mut b = wav::write(48000, 24, false, &[vec![0.2; 300], vec![-0.2; 300]]);
        let mut info = b"INFO".to_vec();
        chunk(&mut info, b"INAM", b"Late name\0");
        chunk(&mut info, b"IGNR", b"Field\0");
        chunk(&mut b, b"LIST", &info);
        let size = (b.len() - 8) as u32;
        b[4..8].copy_from_slice(&size.to_le_bytes());
        let p = dir.join("late.wav");
        fs::write(&p, &b).unwrap();
        let (m, i) = read_meta_file(&p).unwrap();
        assert_eq!(m.name, "Late name");
        assert_eq!(m.category, "Field");
        assert_eq!(
            i,
            Info {
                rate: 48000,
                channels: 2,
                bits: 24,
                frames: 300
            }
        );
        // Updating moves INFO before the audio and keeps the audio.
        let new = Meta {
            name: "Early".into(),
            tags: vec!["wind".into()],
            ..Meta::default()
        };
        update_meta_file(&p, &new).unwrap();
        let after = fs::read(&p).unwrap();
        assert_eq!(data_bytes(&after), data_bytes(&b));
        assert_eq!(read_meta(&after), new);
        assert_eq!(wav::parse(&after).unwrap(), wav::parse(&b).unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn update_keeps_audio_bytes_and_other_chunks() {
        let dir = tmp("update");
        let a = audio(777, false); // odd data length: a pad byte
        let mut b = write_wav24(&a, &full_meta());
        chunk(&mut b, b"cue ", &[1, 2, 3, 4]);
        let size = (b.len() - 8) as u32;
        b[4..8].copy_from_slice(&size.to_le_bytes());
        let p = dir.join("one.wav");
        fs::write(&p, &b).unwrap();
        let m = Meta {
            name: "Renamed".into(),
            category: "Drums".into(),
            root: Some(40),
            ..Meta::default()
        };
        update_meta_file(&p, &m).unwrap();
        let after = fs::read(&p).unwrap();
        assert_eq!(data_bytes(&after), data_bytes(&b));
        assert_eq!(read_meta(&after), m);
        assert!(after.windows(4).any(|w| w == b"cue "));
        assert_eq!(u32_at(&after, 4).unwrap() as usize, after.len() - 8);
        let (rm, info) = read_meta_file(&p).unwrap();
        assert_eq!(rm, m);
        assert_eq!(info.frames, 777);
        // No temporary file left behind.
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        // A file that is not a WAV is refused and left alone.
        let junk = dir.join("junk.wav");
        fs::write(&junk, b"not a wav at all").unwrap();
        assert!(update_meta_file(&junk, &m).is_err());
        assert_eq!(fs::read(&junk).unwrap(), b"not a wav at all");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn broken_files_do_not_panic() {
        let dir = tmp("broken");
        let good = write_wav24(&audio(64, true), &full_meta());
        for n in 0..good.len() {
            let _ = read_meta(&good[..n]);
        }
        let p = dir.join("cut.wav");
        for n in [0, 4, 11, 12, 15, 20, 40, 100, 200, good.len() - 1] {
            fs::write(&p, &good[..n]).unwrap();
            let _ = read_meta_file(&p);
            let _ = update_meta_file(&p, &full_meta());
        }
        let mut bad = good.clone();
        // Huge chunk sizes.
        for i in (16..bad.len().min(200)).step_by(4) {
            bad[i..i + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            let _ = read_meta(&bad);
            fs::write(&p, &bad).unwrap();
            let _ = read_meta_file(&p);
        }
        assert_eq!(read_meta(b"hello"), Meta::default());
        assert!(read_meta_file(&dir.join("missing.wav")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}

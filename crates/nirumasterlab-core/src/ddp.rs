//! DDP 2.0 (Disc Description Protocol) for audio CD masters: writer and
//! reader.
//!
//! # Sources and honesty
//!
//! DDP is owned by DCA (Doug Carson & Associates) and the official
//! specification is licensed, not public. The layout here is the de-facto
//! one, put together from public sources:
//!
//! - ddplib by Suntrip Records (Java, github.com/NonStaticEu/ddplib), whose
//!   DDP 2.0 loaders give the full field order and widths of DDPID, the
//!   DDPMS map packet and the PQ descriptor packet;
//! - DDP_master (Python, github.com/Dazzer1234567/DDP_master), whose field
//!   offsets were taken from a known-good fileset and which writes the
//!   values used here ("VVVMD0" ... "DA70", pregap 150, "017" name length,
//!   control byte as hex of control << 4 | ADR, CHECKSUM.MD5);
//! - cdda2img (github.com/HomerSlated/cdda2img), a DDP 2.0 reader for GEAR
//!   Pro images (per-track TRACKnn.DAT main streams, PQ index 0 and 1);
//! - tool manuals and guides (HOFA CD-Burn.DDP.Master, makeDDP, kuon-rnd)
//!   for the file set: DDPID, DDPMS, PQDESCR, IMAGE.DAT, CDTEXT.BIN and an
//!   MD5 checksum file.
//!
//! The owner must open a written image in an established DDP player (HOFA
//! DDP Player, Sonoris DDP Player, makeDDP) or have the plant check it
//! before sending a production master.
//!
//! # Files written
//!
//! - IMAGE.DAT: the audio, 16-bit little-endian interleaved stereo, the
//!   whole program from disc time 00:00:00 (it includes track 1's 2 second
//!   pregap, see [`crate::cd`]) to the lead-out.
//! - PQDESCR: 64 byte PQ entries: a lead-in entry (track 00, index 00) with
//!   the UPC/EAN, then per track index 00 (track 1 always, others when they
//!   have a pregap), index 01 and any higher indexes, every entry of a track
//!   carrying its ISRC, then the lead-out (track AA, index 01) with the
//!   UPC/EAN. Times are absolute disc time.
//! - CDTEXT.BIN (only when the disc has CD-Text): raw 18 byte packs with no
//!   header, see [`crate::cdtext`].
//! - DDPID: 128 bytes, "DDP 2.00", the UPC/EAN, disc type "CD".
//! - DDPMS: one 128 byte map packet per stream: the main audio stream
//!   (VVVM D0, length in sectors, start 0, "DA70", pregap "0150", file name
//!   IMAGE.DAT), the PQ descriptor (VVVM S0, length in bytes, "PQ DESCR",
//!   PQDESCR) and the CD-Text (VVVM S0, length in bytes, "CDTEXT",
//!   CDTEXT.BIN).
//! - CHECKSUM.MD5: `md5sum` format lines (`<hex>  <name>`) for every other
//!   file, readable by `md5sum -c`.
//!
//! Field layouts (offset, width; text fields left aligned and space padded,
//! numbers zero padded):
//!
//! DDPID: 0,8 level "DDP 2.00"; 8,13 UPC/EAN; 21,8 map stream start; 29,8
//! MSL; 37,1 media number; 38,48 master id; 86,1 book; 87,2 type "CD"; 89,1
//! sides; 90,1 side; 91,1 layers; 92,1 layer; 93,2 user text length; 95,33
//! user text (DVD only fields at 93 to 96 are blank on a CD).
//!
//! DDPMS packet: 0,4 "VVVM"; 4,2 stream type (D0 main, S0 subcode, T0
//! text); 6,8 pointer; 14,8 length (sectors for main data, bytes for
//! subcode); 22,8 start sector; 30,8 subcode descriptor ("PQ DESCR",
//! "CDTEXT"); 38,2 CD mode ("DA"); 40,1 source storage mode; 41,1
//! scrambled; 42,4 pregap part 1; 46,4 pregap part 2 or pause included;
//! 50,4 postgap; 54,1 media number; 55,2 track; 57,2 index; 59,12 ISRC;
//! 71,3 name length ("017"); 74,17 file name; 91,1 new; 92,4 pregap of the
//! next track; 96,8 pause to add; 104,9 starting file offset; 113,15 blank.
//!
//! PQ packet: 0,4 "VVVS"; 4,2 track ("00" lead-in, "AA" lead-out); 6,2
//! index; 8,2 hours; 10,2 minutes; 12,2 seconds; 14,2 frames; 16,2 control
//! byte 1 (hex of control << 4 | ADR 1); 18,2 control byte 2; 20,12 ISRC;
//! 32,13 UPC/EAN; 45,19 user text.
//!
//! The values in fields we do not use (hours, control byte 2) are written as
//! "00"; DDP_master leaves them blank. Readers we know accept both.
//!
//! # Reader
//!
//! The reader accepts: file names in any case; DDPMS naming the PQ stream
//! PQDESCR, PQDESCR.DAT or anything else (whatever DDPMS says); several main
//! streams (TRACKnn.DAT, placed one after the other from their start
//! sectors); an image that starts at track 1 index 1 instead of 00:00:00
//! (the missing pregap reads as silence); PQ entries with or without index
//! 0, blank or numeric hours, a doubled lead-out; missing CD-Text; a
//! checksum file named CHECKSUM.MD5 or any *.md5 in md5sum or BSD format.
//! It does not apply the Red Book rules; call [`crate::cd::red_book_checks`]
//! on the parsed disc for those.

use crate::cd::{self, CdTrack, Disc, BYTES_PER_SECTOR};
use crate::checks::Check;
use crate::md5::{self, Md5};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const DDPID_LEN: usize = 128;
pub const DDPMS_LEN: usize = 128;
pub const PQ_LEN: usize = 64;
pub const IMAGE_NAME: &str = "IMAGE.DAT";
pub const PQ_NAME: &str = "PQDESCR";
pub const CDTEXT_NAME: &str = "CDTEXT.BIN";
pub const DDPID_NAME: &str = "DDPID";
pub const DDPMS_NAME: &str = "DDPMS";
pub const CHECKSUM_NAME: &str = "CHECKSUM.MD5";
/// The longest program the PQ minute field (two digits) can describe.
const MAX_PQ_SECTORS: u32 = 100 * 60 * 75 - 1;

pub struct Written {
    /// (file name, bytes, md5 hex) for every file written, the checksum file last.
    pub files: Vec<(String, u64, String)>,
}

/// One main data stream of the image and where it sits on the disc.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageSegment {
    pub file: PathBuf,
    /// The disc sector of the stream's first sector.
    pub first_sector: u32,
    pub sectors: u32,
    /// Byte offset of the first sector in the file.
    pub byte_offset: u64,
}

#[derive(Clone, Debug)]
pub struct DdpImage {
    pub dir: PathBuf,
    /// Positions are absolute disc sectors, sector 0 being 00:00:00.
    pub disc: Disc,
    /// The (first) main audio stream file.
    pub image_file: PathBuf,
    /// Byte offset in `image_file` of its first sector (0 in every image we know).
    pub image_offset: u64,
    /// File names found in the directory.
    pub files: Vec<String>,
    /// Parse findings and checksum verification results.
    pub checks: Vec<Check>,
    /// The DDPID level, e.g. "DDP 2.00".
    pub ddp_version: String,
    /// Every main stream; sectors not covered by any read as silence.
    pub segments: Vec<ImageSegment>,
}

fn put(rec: &mut [u8], off: usize, width: usize, value: &str) {
    let b = value.as_bytes();
    let n = b.len().min(width);
    rec[off..off + n].copy_from_slice(&b[..n]);
}

fn field(rec: &[u8], off: usize, width: usize) -> String {
    rec.get(off..off + width)
        .map(|b| {
            b.iter()
                .map(|&c| if c == 0 { ' ' } else { c as char })
                .collect::<String>()
                .trim()
                .to_string()
        })
        .unwrap_or_default()
}

fn num(rec: &[u8], off: usize, width: usize) -> Option<u64> {
    let f = field(rec, off, width);
    if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
        None
    } else {
        f.parse().ok()
    }
}

fn ddpid(disc: &Disc) -> Vec<u8> {
    let mut r = vec![b' '; DDPID_LEN];
    put(&mut r, 0, 8, "DDP 2.00");
    put(&mut r, 8, 13, &disc.upc_ean);
    put(&mut r, 87, 2, "CD");
    r
}

struct MapPacket<'a> {
    stream_type: &'a str,
    length: u64,
    start: Option<u32>,
    subcode: &'a str,
    cd_mode: &'a str,
    pregap: Option<u32>,
    file: &'a str,
}

fn map_packet(p: &MapPacket) -> Vec<u8> {
    let mut r = vec![b' '; DDPMS_LEN];
    put(&mut r, 0, 4, "VVVM");
    put(&mut r, 4, 2, p.stream_type);
    put(&mut r, 14, 8, &format!("{:08}", p.length));
    if let Some(s) = p.start {
        put(&mut r, 22, 8, &format!("{s:08}"));
    }
    put(&mut r, 30, 8, p.subcode);
    put(&mut r, 38, 4, p.cd_mode);
    if let Some(g) = p.pregap {
        put(&mut r, 46, 4, &format!("{g:04}"));
    }
    put(&mut r, 71, 3, "017");
    put(&mut r, 74, 17, p.file);
    r
}

fn pq_entry(track: &str, index: u32, sector: u32, control: u8, isrc: &str, upc: &str) -> Vec<u8> {
    let mut r = vec![b' '; PQ_LEN];
    let (m, s, f) = cd::msf(sector);
    put(&mut r, 0, 4, "VVVS");
    put(&mut r, 4, 2, track);
    put(&mut r, 6, 2, &format!("{index:02}"));
    put(&mut r, 8, 8, &format!("00{m:02}{s:02}{f:02}"));
    put(&mut r, 16, 2, &format!("{:02X}", (control << 4) | 1));
    put(&mut r, 18, 2, "00");
    put(&mut r, 20, 12, isrc);
    put(&mut r, 32, 13, upc);
    r
}

fn pq_descr(disc: &Disc) -> Vec<u8> {
    let mut out = Vec::new();
    let first = &disc.tracks[0];
    out.extend(pq_entry("00", 0, 0, first.control(), "", &disc.upc_ean));
    for (i, t) in disc.tracks.iter().enumerate() {
        let tn = format!("{:02}", i + 1);
        let c = t.control();
        if t.pregap_start < t.start || (i == 0 && t.start > 0) {
            out.extend(pq_entry(&tn, 0, t.pregap_start, c, &t.isrc, ""));
        }
        out.extend(pq_entry(&tn, 1, t.start, c, &t.isrc, ""));
        for (k, &x) in t.indexes.iter().enumerate() {
            out.extend(pq_entry(&tn, k as u32 + 2, x, c, &t.isrc, ""));
        }
    }
    let last = disc.tracks.last().map(|t| t.control()).unwrap_or(0);
    out.extend(pq_entry(
        "AA",
        1,
        disc.total_sectors,
        last,
        "",
        &disc.upc_ean,
    ));
    out
}

fn validate_for_write(disc: &Disc) -> Result<(), String> {
    let n = disc.tracks.len();
    if n == 0 || n > cd::MAX_TRACKS {
        return Err(format!("A DDP needs 1 to 99 tracks, this disc has {n}."));
    }
    if disc.total_sectors > MAX_PQ_SECTORS {
        return Err("The disc is longer than the PQ times can describe (99:59:74).".into());
    }
    if disc.tracks[0].pregap_start != 0 {
        return Err("Track 1 index 0 must be at sector 0, the start of the image.".into());
    }
    let mut prev: Option<u32> = None;
    for (i, t) in disc.tracks.iter().enumerate() {
        let end = cd::track_end(disc, i);
        if t.pregap_start > t.start
            || prev.is_some_and(|p| t.pregap_start <= p)
            || t.start >= disc.total_sectors
        {
            return Err(format!("Track {} positions are out of order.", i + 1));
        }
        let mut last = t.start;
        for &x in &t.indexes {
            if x <= last || x >= end {
                return Err(format!("Track {} indexes are out of order.", i + 1));
            }
            last = x;
        }
        if t.indexes.len() > cd::MAX_EXTRA_INDEXES {
            return Err(format!("Track {} has more than 99 indexes.", i + 1));
        }
        if !t.isrc.is_empty() && !cd::valid_isrc(&t.isrc) {
            return Err(format!(
                "Track {} has an invalid ISRC \"{}\".",
                i + 1,
                t.isrc
            ));
        }
        prev = Some(last);
    }
    if !disc.upc_ean.is_empty() && !cd::valid_ean13(&disc.upc_ean) {
        return Err(format!("The UPC/EAN \"{}\" is invalid.", disc.upc_ean));
    }
    Ok(())
}

fn write_file(dir: &Path, name: &str, data: &[u8]) -> Result<(String, u64, String), String> {
    std::fs::write(dir.join(name), data).map_err(|e| format!("Cannot write {name}: {e}"))?;
    Ok((
        name.to_string(),
        data.len() as u64,
        md5::hex(&md5::digest(data)),
    ))
}

/// Write a DDP 2.0 file set into `out_dir` (created if needed; our files are
/// replaced, a stale CD-Text file is removed). `pcm` holds the whole audio
/// image as 16-bit little-endian interleaved stereo, exactly
/// `disc.total_sectors * 2352` bytes; it is streamed into IMAGE.DAT.
pub fn write(disc: &Disc, pcm: &Path, out_dir: &Path) -> Result<Written, String> {
    validate_for_write(disc)?;
    let want = cd::sector_to_byte(disc.total_sectors);
    let have = std::fs::metadata(pcm)
        .map_err(|e| format!("Cannot read {}: {e}", pcm.display()))?
        .len();
    if have != want {
        return Err(format!(
            "The PCM image is {have} bytes; the disc needs {want} ({} sectors).",
            disc.total_sectors
        ));
    }
    let packs = crate::cdtext::encode_bytes(disc);
    if packs.len() / crate::cdtext::PACK_LEN > crate::cdtext::MAX_PACKS {
        return Err("The CD-Text is too long for one block; shorten the texts.".into());
    }
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("Cannot create {}: {e}", out_dir.display()))?;

    // Remove our own earlier files (in any case) so no stale one survives.
    let ours = [
        IMAGE_NAME,
        PQ_NAME,
        CDTEXT_NAME,
        DDPID_NAME,
        DDPMS_NAME,
        CHECKSUM_NAME,
    ];
    if let Ok(rd) = std::fs::read_dir(out_dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if ours.iter().any(|o| o.eq_ignore_ascii_case(&name)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    let mut files = Vec::new();
    // IMAGE.DAT, streamed.
    {
        let mut src = File::open(pcm).map_err(|e| format!("Cannot open the PCM: {e}"))?;
        let dst_path = out_dir.join(IMAGE_NAME);
        let mut dst =
            File::create(&dst_path).map_err(|e| format!("Cannot create {IMAGE_NAME}: {e}"))?;
        let mut m = Md5::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut total = 0u64;
        loop {
            let n = src
                .read(&mut buf)
                .map_err(|e| format!("Cannot read the PCM: {e}"))?;
            if n == 0 {
                break;
            }
            m.update(&buf[..n]);
            dst.write_all(&buf[..n])
                .map_err(|e| format!("Cannot write {IMAGE_NAME}: {e}"))?;
            total += n as u64;
        }
        dst.sync_all()
            .map_err(|e| format!("Cannot write {IMAGE_NAME}: {e}"))?;
        if total != want {
            return Err("The PCM image changed size while it was copied.".into());
        }
        files.push((IMAGE_NAME.to_string(), total, md5::hex(&m.finish())));
    }
    let pq = pq_descr(disc);
    files.push(write_file(out_dir, PQ_NAME, &pq)?);
    if !packs.is_empty() {
        files.push(write_file(out_dir, CDTEXT_NAME, &packs)?);
    }
    files.push(write_file(out_dir, DDPID_NAME, &ddpid(disc))?);
    let mut ms = map_packet(&MapPacket {
        stream_type: "D0",
        length: disc.total_sectors as u64,
        start: Some(0),
        subcode: "",
        cd_mode: "DA70",
        pregap: Some(disc.tracks[0].start),
        file: IMAGE_NAME,
    });
    ms.extend(map_packet(&MapPacket {
        stream_type: "S0",
        length: pq.len() as u64,
        start: None,
        subcode: "PQ DESCR",
        cd_mode: "",
        pregap: None,
        file: PQ_NAME,
    }));
    if !packs.is_empty() {
        ms.extend(map_packet(&MapPacket {
            stream_type: "S0",
            length: packs.len() as u64,
            start: None,
            subcode: "CDTEXT",
            cd_mode: "",
            pregap: None,
            file: CDTEXT_NAME,
        }));
    }
    files.push(write_file(out_dir, DDPMS_NAME, &ms)?);
    let sums: String = files
        .iter()
        .map(|(name, _, hex)| format!("{hex}  {name}\n"))
        .collect();
    files.push(write_file(out_dir, CHECKSUM_NAME, sums.as_bytes())?);
    Ok(Written { files })
}

struct PqEntry {
    track: String,
    index: u32,
    sector: u32,
    control: u8,
    isrc: String,
    upc: String,
}

fn parse_pq(data: &[u8], checks: &mut Vec<Check>) -> Vec<PqEntry> {
    if data.len() % PQ_LEN != 0 {
        checks.push(Check::warn(
            "ddp.pq_size",
            format!(
                "The PQ descriptor is {} bytes, not a whole number of 64 byte entries.",
                data.len()
            ),
        ));
    }
    let mut out = Vec::new();
    for (k, r) in data.chunks_exact(PQ_LEN).enumerate() {
        if &r[0..4] != b"VVVS" {
            checks.push(Check::warn(
                "ddp.pq_entry",
                format!("PQ entry {k} does not start with VVVS; it was skipped."),
            ));
            continue;
        }
        let track = field(r, 4, 2).to_ascii_uppercase();
        let index = num(r, 6, 2).unwrap_or(1) as u32;
        let hours = num(r, 8, 2).unwrap_or(0) as u32;
        let (Some(m), Some(s), Some(f)) = (num(r, 10, 2), num(r, 12, 2), num(r, 14, 2)) else {
            checks.push(Check::warn(
                "ddp.pq_entry",
                format!("PQ entry {k} has no valid time; it was skipped."),
            ));
            continue;
        };
        let sector = ((hours * 60 + m as u32) * 60 + s as u32) * 75 + f as u32;
        let cb = field(r, 16, 2);
        let control = match u8::from_str_radix(&cb, 16) {
            Ok(v) => v >> 4,
            Err(_) => {
                if !cb.is_empty() {
                    checks.push(Check::warn(
                        "ddp.pq_entry",
                        format!("PQ entry {k} has an unreadable control byte \"{cb}\"."),
                    ));
                }
                0
            }
        };
        out.push(PqEntry {
            track,
            index,
            sector,
            control,
            isrc: cd::normalize_isrc(&field(r, 20, 12)),
            upc: field(r, 32, 13),
        });
    }
    out
}

fn find_file(names: &[String], dir: &Path, want: &str) -> Option<PathBuf> {
    names
        .iter()
        .find(|n| n.as_str() == want)
        .or_else(|| names.iter().find(|n| n.eq_ignore_ascii_case(want)))
        .map(|n| dir.join(n))
}

struct Stream {
    kind: String,
    subcode: String,
    length: Option<u64>,
    start: Option<u64>,
    pregap: Option<u64>,
    file: String,
}

fn parse_ddpms(data: &[u8], checks: &mut Vec<Check>) -> Vec<Stream> {
    if data.len() % DDPMS_LEN != 0 {
        checks.push(Check::warn(
            "ddp.ddpms_size",
            format!(
                "DDPMS is {} bytes, not a whole number of 128 byte packets.",
                data.len()
            ),
        ));
    }
    let mut out = Vec::new();
    for (k, r) in data.chunks_exact(DDPMS_LEN).enumerate() {
        if &r[0..4] != b"VVVM" {
            checks.push(Check::warn(
                "ddp.ddpms_packet",
                format!("DDPMS packet {k} does not start with VVVM; it was skipped."),
            ));
            continue;
        }
        let siz = num(r, 71, 3).map(|n| n as usize).unwrap_or(17).clamp(1, 54);
        let file = field(r, 74, siz);
        let ofs = field(r, 104, 9);
        if !ofs.is_empty() && num(r, 104, 9) != Some(0) {
            checks.push(Check::warn(
                "ddp.ddpms_offset",
                format!("DDPMS packet {k} has a starting file offset \"{ofs}\", which is ignored."),
            ));
        }
        out.push(Stream {
            kind: field(r, 4, 2).to_ascii_uppercase(),
            subcode: field(r, 30, 8).to_ascii_uppercase(),
            length: num(r, 14, 8),
            start: num(r, 22, 8),
            pregap: num(r, 46, 4),
            file,
        });
    }
    out
}

fn parse_checksums(text: &str) -> Vec<(String, String)> {
    let is_hex = |s: &str| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        // BSD: MD5 (name) = hex
        if let Some(rest) = line.strip_prefix("MD5 (") {
            if let Some((name, hex)) = rest.rsplit_once(") = ") {
                if is_hex(hex.trim()) {
                    out.push((name.to_string(), hex.trim().to_ascii_lowercase()));
                }
            }
            continue;
        }
        // md5sum: hex  name / hex *name
        if line.len() > 33 && is_hex(&line[..32]) {
            let name = line[32..].trim_start().trim_start_matches('*').trim();
            if !name.is_empty() {
                out.push((name.to_string(), line[..32].to_ascii_lowercase()));
            }
            continue;
        }
        // name hex (or name: hex, name = hex)
        if let Some((name, hex)) = line.rsplit_once(char::is_whitespace) {
            if is_hex(hex) {
                let name = name.trim().trim_end_matches([':', '=']).trim();
                out.push((name.to_string(), hex.to_ascii_lowercase()));
            }
        }
    }
    out
}

/// Read a DDP file set: DDPID, DDPMS, the PQ descriptor and the CD-Text,
/// and verify the MD5 checksums when a checksum file is there.
pub fn read(dir: &Path) -> Result<DdpImage, String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map_err(|e| format!("Cannot read {}: {e}", dir.display()))?
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    let mut checks = Vec::new();
    let read_all =
        |p: &Path| std::fs::read(p).map_err(|e| format!("Cannot read {}: {e}", p.display()));

    // DDPID.
    let id_path = find_file(&names, dir, DDPID_NAME).ok_or("No DDPID file: this is not a DDP.")?;
    let id = read_all(&id_path)?;
    if id.len() < 8 || !id.starts_with(b"DDP ") {
        return Err("DDPID does not start with \"DDP \".".into());
    }
    if id.len() != DDPID_LEN {
        checks.push(Check::warn(
            "ddp.ddpid_size",
            format!("DDPID is {} bytes, expected 128.", id.len()),
        ));
    }
    let ddp_version = field(&id, 0, 8);
    if !ddp_version.starts_with("DDP 2.") {
        checks.push(Check::warn(
            "ddp.version",
            format!("{ddp_version} is not DDP 2.x; the fields may differ."),
        ));
    }
    let mut upc = field(&id, 8, 13);
    let disc_type = field(&id, 87, 2);
    if !disc_type.is_empty() && disc_type != "CD" {
        checks.push(Check::warn(
            "ddp.disc_type",
            format!("DDPID says the disc type is \"{disc_type}\", not CD."),
        ));
    }

    // DDPMS.
    let streams = match find_file(&names, dir, DDPMS_NAME) {
        Some(p) => parse_ddpms(&read_all(&p)?, &mut checks),
        None => {
            checks.push(Check::warn(
                "ddp.ddpms_missing",
                "No DDPMS file; looking for IMAGE.DAT, PQDESCR and CDTEXT.BIN by name.",
            ));
            Vec::new()
        }
    };
    let mut mains: Vec<&Stream> = streams.iter().filter(|s| s.kind.starts_with('D')).collect();
    mains.sort_by_key(|s| s.start.unwrap_or(0));
    let pq_stream = streams
        .iter()
        .find(|s| s.kind.starts_with('S') && s.subcode.replace(' ', "") == "PQDESCR");
    let text_stream = streams
        .iter()
        .find(|s| s.kind.starts_with('S') && s.subcode.starts_with("CDTEXT"));
    for s in &streams {
        let known = s.kind.starts_with('D')
            || pq_stream.is_some_and(|p| std::ptr::eq(p, s))
            || text_stream.is_some_and(|p| std::ptr::eq(p, s));
        if !known {
            checks.push(Check::info(
                "ddp.stream_ignored",
                format!("Stream {} ({} {}) is not used.", s.file, s.kind, s.subcode),
            ));
        }
    }

    // PQ descriptor.
    let pq_path = match pq_stream {
        Some(s) => find_file(&names, dir, &s.file)
            .ok_or_else(|| format!("DDPMS names the PQ stream {}, which is missing.", s.file))?,
        None => ["PQDESCR", "PQDESCR.DAT", "PQ_DESCR", "PQ DESCR"]
            .iter()
            .find_map(|n| find_file(&names, dir, n))
            .ok_or("No PQ descriptor stream.")?,
    };
    let pq_data = read_all(&pq_path)?;
    if let Some(len) = pq_stream.and_then(|s| s.length) {
        if len != pq_data.len() as u64 {
            checks.push(Check::warn(
                "ddp.pq_size",
                format!(
                    "DDPMS says the PQ stream is {len} bytes, the file is {}.",
                    pq_data.len()
                ),
            ));
        }
    }
    let entries = parse_pq(&pq_data, &mut checks);

    // Tracks from the PQ entries.
    let mut disc = Disc::default();
    let mut leadout: Option<u32> = None;
    let mut by_track: Vec<Vec<&PqEntry>> = Vec::new();
    for e in &entries {
        match e.track.as_str() {
            "00" => {
                if !e.upc.is_empty() && upc.is_empty() {
                    upc = e.upc.clone();
                }
            }
            "AA" => {
                if leadout.is_some_and(|l| l != e.sector) {
                    checks.push(Check::warn(
                        "ddp.leadout",
                        "The PQ descriptor has lead-out entries with different times.",
                    ));
                }
                leadout.get_or_insert(e.sector);
            }
            t => match t.parse::<usize>() {
                Ok(n) if (1..=99).contains(&n) => {
                    if by_track.len() < n {
                        by_track.resize_with(n, Vec::new);
                    }
                    by_track[n - 1].push(e);
                }
                _ => checks.push(Check::warn(
                    "ddp.pq_entry",
                    format!("PQ entry with track \"{t}\" was skipped."),
                )),
            },
        }
        if !e.upc.is_empty() && !upc.is_empty() && e.upc != upc {
            checks.push(Check::warn(
                "ddp.upc_mismatch",
                format!(
                    "The PQ descriptor carries UPC/EAN {}, DDPID has {upc}.",
                    e.upc
                ),
            ));
        }
    }
    for (i, es) in by_track.iter().enumerate() {
        let tn = i + 1;
        if es.is_empty() {
            return Err(format!("The PQ descriptor has no entry for track {tn}."));
        }
        let mut t = CdTrack::default();
        let start = es
            .iter()
            .find(|e| e.index == 1)
            .map(|e| e.sector)
            .ok_or_else(|| format!("Track {tn} has no index 1 in the PQ descriptor."))?;
        t.start = start;
        t.pregap_start = es
            .iter()
            .find(|e| e.index == 0)
            .map(|e| e.sector)
            .unwrap_or(if i == 0 { 0 } else { start });
        let mut extra: Vec<&&PqEntry> = es.iter().filter(|e| e.index >= 2).collect();
        extra.sort_by_key(|e| e.index);
        for (k, e) in extra.iter().enumerate() {
            if e.index as usize != k + 2 {
                checks.push(Check::warn(
                    "ddp.index_numbers",
                    format!("Track {tn} index numbers skip to {}.", e.index),
                ));
            }
        }
        t.indexes = extra.iter().map(|e| e.sector).collect();
        let main = es.iter().find(|e| e.index == 1).unwrap_or(&es[0]);
        t.pre_emphasis = main.control & 1 != 0;
        t.copy_permitted = main.control & 2 != 0;
        if main.control & 4 != 0 {
            checks.push(Check::fail(
                "ddp.data_track",
                format!("Track {tn} is flagged as a data track."),
            ));
        }
        for e in es.iter() {
            if !e.isrc.is_empty() {
                if t.isrc.is_empty() {
                    t.isrc = e.isrc.clone();
                } else if t.isrc != e.isrc {
                    checks.push(Check::warn(
                        "ddp.isrc_mismatch",
                        format!("Track {tn} entries carry different ISRCs."),
                    ));
                }
            }
        }
        disc.tracks.push(t);
    }
    if disc.tracks.is_empty() {
        return Err("The PQ descriptor lists no tracks.".into());
    }
    disc.upc_ean = upc;

    // Main streams.
    let mut segments = Vec::new();
    if mains.is_empty() {
        let p = find_file(&names, dir, IMAGE_NAME).ok_or("No main audio stream.")?;
        let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        segments.push(ImageSegment {
            file: p,
            first_sector: 0,
            sectors: (len / BYTES_PER_SECTOR as u64) as u32,
            byte_offset: 0,
        });
    } else {
        let mut next: Option<u32> = None;
        for s in &mains {
            let p = find_file(&names, dir, &s.file).ok_or_else(|| {
                format!("DDPMS names the audio stream {}, which is missing.", s.file)
            })?;
            let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            let file_sectors = len / BYTES_PER_SECTOR as u64;
            if len % BYTES_PER_SECTOR as u64 != 0 {
                checks.push(Check::warn(
                    "ddp.image_size",
                    format!("{} is not a whole number of 2352 byte sectors.", s.file),
                ));
            }
            let sectors = match s.length {
                Some(l) if l > file_sectors => {
                    checks.push(Check::fail(
                        "ddp.image_size",
                        format!("{} holds {file_sectors} sectors; DDPMS says {l}.", s.file),
                    ));
                    file_sectors
                }
                Some(l) => {
                    if l < file_sectors {
                        checks.push(Check::warn(
                            "ddp.image_size",
                            format!("{} holds {file_sectors} sectors; DDPMS says {l}.", s.file),
                        ));
                    }
                    l
                }
                None => file_sectors,
            } as u32;
            let first = match (next, s.start) {
                (None, st) => st.unwrap_or(0) as u32,
                (Some(n), Some(st)) if st as u32 >= n => st as u32,
                (Some(n), _) => n,
            };
            next = Some(first + sectors);
            segments.push(ImageSegment {
                file: p,
                first_sector: first,
                sectors,
                byte_offset: 0,
            });
        }
        if let Some(g) = mains[0].pregap {
            if g != disc.tracks[0].start as u64 && g != 0 {
                checks.push(Check::info(
                    "ddp.pregap",
                    format!(
                        "DDPMS says {g} sectors of pregap are included; track 1 index 1 is at {}.",
                        cd::format_msf(disc.tracks[0].start)
                    ),
                ));
            }
        }
    }
    let audio: u32 = segments.iter().map(|s| s.sectors).sum();
    let image_end = segments
        .last()
        .map(|s| s.first_sector + s.sectors)
        .unwrap_or(0);
    let t1 = disc.tracks[0].start;
    match leadout {
        Some(l) => {
            if image_end != l && segments[0].first_sector == 0 && audio + t1 == l {
                let mut at = t1;
                for s in &mut segments {
                    s.first_sector = at;
                    at += s.sectors;
                }
                checks.push(Check::info(
                    "ddp.image_layout",
                    "The audio starts at track 1 index 1; the pregap before it reads as silence.",
                ));
            } else if image_end != l {
                checks.push(Check::fail(
                    "ddp.image_length",
                    format!(
                        "The audio ends at {}, the lead-out is at {}.",
                        cd::format_msf(image_end),
                        cd::format_msf(l)
                    ),
                ));
            }
            disc.total_sectors = l;
        }
        None => {
            checks.push(Check::warn(
                "ddp.leadout",
                "The PQ descriptor has no lead-out entry; the image length is used.",
            ));
            disc.total_sectors = image_end;
        }
    }

    // CD-Text.
    let text_path = match text_stream {
        Some(s) => {
            let p = find_file(&names, dir, &s.file);
            if p.is_none() {
                checks.push(Check::fail(
                    "ddp.cdtext_missing",
                    format!(
                        "DDPMS names the CD-Text stream {}, which is missing.",
                        s.file
                    ),
                ));
            }
            p
        }
        None => {
            let p = find_file(&names, dir, CDTEXT_NAME);
            if p.is_some() {
                checks.push(Check::info(
                    "ddp.cdtext_unlisted",
                    "CDTEXT.BIN is present but not listed in DDPMS; it was read anyway.",
                ));
            }
            p
        }
    };
    if let Some(p) = text_path {
        let data = read_all(&p)?;
        match crate::cdtext::decode(&data) {
            Ok((text, problems)) => {
                for pr in problems {
                    checks.push(Check::warn("ddp.cdtext", pr));
                }
                merge_text(&mut disc, &text, &mut checks);
                checks.push(Check::pass("ddp.cdtext", "CD-Text read."));
            }
            Err(e) => checks.push(Check::fail("ddp.cdtext", e)),
        }
    }

    // Checksums.
    let mut listed: Vec<String> = Vec::new();
    let sum_files: Vec<&String> = names
        .iter()
        .filter(|n| n.to_ascii_lowercase().ends_with(".md5"))
        .collect();
    if sum_files.is_empty() {
        checks.push(Check::warn(
            "ddp.checksum_missing",
            "No MD5 checksum file; the files cannot be verified.",
        ));
    }
    for sf in &sum_files {
        let text = String::from_utf8_lossy(&read_all(&dir.join(sf))?).to_string();
        let lines = parse_checksums(&text);
        if lines.is_empty() {
            checks.push(Check::warn(
                "ddp.checksum_format",
                format!("{sf} has no checksum lines we can read."),
            ));
        }
        for (name, hex) in lines {
            let base = name.rsplit(['/', '\\']).next().unwrap_or(&name).to_string();
            listed.push(base.to_ascii_lowercase());
            match find_file(&names, dir, &base) {
                None => checks.push(Check::fail(
                    "ddp.checksum",
                    format!("{sf} lists {base}, which is missing."),
                )),
                Some(p) => match md5::file_hex(&p) {
                    Ok(h) if h == hex => checks.push(Check::pass(
                        "ddp.checksum",
                        format!("{base} matches its MD5."),
                    )),
                    Ok(h) => checks.push(Check::fail(
                        "ddp.checksum",
                        format!("{base} does not match its MD5 (listed {hex}, file {h})."),
                    )),
                    Err(e) => checks.push(Check::fail(
                        "ddp.checksum",
                        format!("Cannot read {base}: {e}"),
                    )),
                },
            }
        }
    }
    if !sum_files.is_empty() {
        let mut set: Vec<PathBuf> = vec![id_path.clone(), pq_path.clone()];
        if let Some(p) = find_file(&names, dir, DDPMS_NAME) {
            set.push(p);
        }
        set.extend(segments.iter().map(|s| s.file.clone()));
        if let Some(s) = text_stream {
            if let Some(p) = find_file(&names, dir, &s.file) {
                set.push(p);
            }
        }
        for p in set {
            let n = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            if !listed.contains(&n.to_ascii_lowercase()) {
                checks.push(Check::warn(
                    "ddp.checksum_unlisted",
                    format!("{n} has no MD5 in the checksum file."),
                ));
            }
        }
    }

    Ok(DdpImage {
        dir: dir.to_path_buf(),
        disc,
        image_file: segments[0].file.clone(),
        image_offset: segments[0].byte_offset,
        files: names,
        checks,
        ddp_version,
        segments,
    })
}

fn merge_text(disc: &mut Disc, text: &Disc, checks: &mut Vec<Check>) {
    disc.title = text.title.clone();
    disc.performer = text.performer.clone();
    disc.songwriter = text.songwriter.clone();
    disc.composer = text.composer.clone();
    disc.arranger = text.arranger.clone();
    disc.message = text.message.clone();
    disc.genre = text.genre.clone();
    if !text.upc_ean.is_empty() {
        if disc.upc_ean.is_empty() {
            disc.upc_ean = text.upc_ean.clone();
        } else if disc.upc_ean != text.upc_ean {
            checks.push(Check::warn(
                "ddp.upc_mismatch",
                format!(
                    "CD-Text carries UPC/EAN {}, the PQ data has {}.",
                    text.upc_ean, disc.upc_ean
                ),
            ));
        }
    }
    if text.tracks.len() != disc.tracks.len() {
        checks.push(Check::warn(
            "ddp.cdtext_tracks",
            format!(
                "CD-Text describes {} tracks, the PQ data {}.",
                text.tracks.len(),
                disc.tracks.len()
            ),
        ));
    }
    for (i, (t, x)) in disc.tracks.iter_mut().zip(&text.tracks).enumerate() {
        t.title = x.title.clone();
        t.performer = x.performer.clone();
        t.songwriter = x.songwriter.clone();
        t.composer = x.composer.clone();
        t.arranger = x.arranger.clone();
        t.message = x.message.clone();
        let isrc = cd::normalize_isrc(&x.isrc);
        if !isrc.is_empty() {
            if t.isrc.is_empty() {
                t.isrc = isrc;
            } else if t.isrc != isrc {
                checks.push(Check::warn(
                    "ddp.isrc_mismatch",
                    format!(
                        "Track {} CD-Text ISRC {isrc} differs from the PQ ISRC {}.",
                        i + 1,
                        t.isrc
                    ),
                ));
            }
        }
    }
}

/// Interleaved stereo samples of `sectors` sectors from `start_sector`
/// (absolute disc sectors). Sectors no main stream covers read as silence.
pub fn read_range_pcm(img: &DdpImage, start_sector: u32, sectors: u32) -> Result<Vec<i16>, String> {
    let end = start_sector as u64 + sectors as u64;
    if end > img.disc.total_sectors as u64 {
        return Err(format!(
            "Sectors {start_sector} to {end} reach past the end of the disc ({}).",
            img.disc.total_sectors
        ));
    }
    let per = cd::SAMPLES_PER_SECTOR * 2;
    let mut out = vec![0i16; sectors as usize * per];
    for seg in &img.segments {
        let a = start_sector.max(seg.first_sector);
        let b = (end as u32).min(seg.first_sector + seg.sectors);
        if a >= b {
            continue;
        }
        let mut f = File::open(&seg.file)
            .map_err(|e| format!("Cannot open {}: {e}", seg.file.display()))?;
        f.seek(SeekFrom::Start(
            seg.byte_offset + cd::sector_to_byte(a - seg.first_sector),
        ))
        .map_err(|e| format!("Cannot seek in {}: {e}", seg.file.display()))?;
        let mut bytes = vec![0u8; (b - a) as usize * BYTES_PER_SECTOR];
        f.read_exact(&mut bytes)
            .map_err(|e| format!("Cannot read {}: {e}", seg.file.display()))?;
        let o = (a - start_sector) as usize * per;
        for (k, c) in bytes.chunks_exact(2).enumerate() {
            out[o + k] = i16::from_le_bytes([c[0], c[1]]);
        }
    }
    Ok(out)
}

/// Interleaved stereo samples of track `track` (0-based, as in
/// `disc.tracks`) from index 1 to the track end.
pub fn read_track_pcm(img: &DdpImage, track: usize) -> Result<Vec<i16>, String> {
    let t = img
        .disc
        .tracks
        .get(track)
        .ok_or_else(|| format!("There is no track {}.", track + 1))?;
    let end = cd::track_end(&img.disc, track);
    if end < t.start {
        return Err(format!("Track {} ends before it starts.", track + 1));
    }
    read_range_pcm(img, t.start, end - t.start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Level;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            use std::sync::atomic::{AtomicU32, Ordering};
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!(
                "nml-ddp-{tag}-{}-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn noise(samples: usize, seed: u32) -> Vec<i16> {
        let mut x = seed.wrapping_mul(2654435761).wrapping_add(1);
        (0..samples)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as i16
            })
            .collect()
    }

    fn le(s: &[i16]) -> Vec<u8> {
        s.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn sample_disc() -> Disc {
        let mut d = Disc {
            upc_ean: "4006381333931".into(),
            title: "Night Album".into(),
            performer: "The Band".into(),
            genre: "Rock".into(),
            message: "Mastered with care".into(),
            ..Default::default()
        };
        // Track 1: 0 / 150, index 2 at 300; track 2 pregap 75; track 3 no pregap.
        d.tracks = vec![
            CdTrack {
                title: "First \u{e5}".into(),
                isrc: "USRC17607839".into(),
                pregap_start: 0,
                start: 150,
                indexes: vec![300],
                copy_permitted: true,
                ..Default::default()
            },
            CdTrack {
                title: "Second".into(),
                performer: "Guest".into(),
                isrc: "USRC17607840".into(),
                pregap_start: 525,
                start: 600,
                pre_emphasis: true,
                ..Default::default()
            },
            CdTrack {
                title: "Third".into(),
                isrc: "USRC17607841".into(),
                pregap_start: 1000,
                start: 1000,
                ..Default::default()
            },
        ];
        d.total_sectors = 1310;
        d
    }

    #[test]
    fn write_read_bit_exact() {
        let tmp = TempDir::new("rt");
        let disc = sample_disc();
        let pcm = noise(disc.total_sectors as usize * 588 * 2, 7);
        let pcm_path = tmp.0.join("in.pcm");
        std::fs::write(&pcm_path, le(&pcm)).unwrap();
        let out = tmp.0.join("ddp");
        let w = write(&disc, &pcm_path, &out).unwrap();
        let names: Vec<&str> = w.files.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(
            names,
            [
                IMAGE_NAME,
                PQ_NAME,
                CDTEXT_NAME,
                DDPID_NAME,
                DDPMS_NAME,
                CHECKSUM_NAME
            ]
        );
        assert_eq!(w.files[0].2, md5::file_hex(&pcm_path).unwrap());
        assert_eq!(std::fs::read(out.join(DDPID_NAME)).unwrap().len(), 128);
        assert_eq!(std::fs::read(out.join(DDPMS_NAME)).unwrap().len(), 3 * 128);

        let img = read(&out).unwrap();
        assert!(
            img.checks.iter().all(|c| c.level == Level::Pass),
            "{:#?}",
            img.checks
        );
        assert_eq!(
            img.checks
                .iter()
                .filter(|c| c.code == "ddp.checksum")
                .count(),
            5
        );
        assert_eq!(img.ddp_version, "DDP 2.00");
        assert_eq!(img.disc, disc);
        for i in 0..disc.tracks.len() {
            let got = read_track_pcm(&img, i).unwrap();
            let a = cd::sector_to_samples(disc.tracks[i].start) as usize * 2;
            let b = cd::sector_to_samples(cd::track_end(&disc, i)) as usize * 2;
            assert_eq!(got, &pcm[a..b], "track {}", i + 1);
        }
        assert_eq!(read_range_pcm(&img, 0, 1310).unwrap(), pcm);
        assert!(read_range_pcm(&img, 1300, 11).is_err());

        // The checksum file works with md5sum's format.
        let sums = std::fs::read_to_string(out.join(CHECKSUM_NAME)).unwrap();
        assert!(sums.contains(&format!("{}  IMAGE.DAT\n", w.files[0].2)));

        // Corrupt one byte of the image.
        let img_path = out.join(IMAGE_NAME);
        let mut bytes = std::fs::read(&img_path).unwrap();
        bytes[123_456] ^= 1;
        std::fs::write(&img_path, bytes).unwrap();
        let bad = read(&out).unwrap();
        assert!(bad.checks.iter().any(|c| c.code == "ddp.checksum"
            && c.level == Level::Fail
            && c.message.contains("IMAGE.DAT")));
    }

    /// The written fileset read by an independent checker
    /// (tools/ddp-check.py, Python, no shared code), compared field by field.
    #[test]
    fn an_independent_reader_agrees() {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/ddp-check.py");
        let Ok(st) = std::process::Command::new("python3")
            .arg("--version")
            .output()
        else {
            eprintln!("python3 not found: independent DDP check skipped");
            return;
        };
        assert!(st.status.success());
        let tmp = TempDir::new("indep");
        let disc = sample_disc();
        let pcm = noise(disc.total_sectors as usize * 588 * 2, 3);
        let pcm_path = tmp.0.join("in.pcm");
        std::fs::write(&pcm_path, le(&pcm)).unwrap();
        let out = tmp.0.join("ddp");
        write(&disc, &pcm_path, &out).unwrap();
        let run = std::process::Command::new("python3")
            .arg("-I")
            .arg(&script)
            .arg(&out)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&run.stdout).to_string();
        assert!(
            run.status.success(),
            "{text}\n{}",
            String::from_utf8_lossy(&run.stderr)
        );
        // A small JSON reading by hand: the values the checker found.
        let has = |k: &str| text.contains(k);
        assert!(
            has(&format!("\"total_sectors\": {}", disc.total_sectors)),
            "{text}"
        );
        assert!(has(&format!("\"upc_ean\": \"{}\"", disc.upc_ean)), "{text}");
        assert!(has("\"md5_files\": 5"), "{text}");
        for t in &disc.tracks {
            if !t.isrc.is_empty() {
                assert!(has(&format!("\"isrc\": \"{}\"", t.isrc)), "{text}");
            }
            assert!(has(&format!("\"1\": {}", t.start)), "{text}");
            for x in &t.indexes {
                assert!(has(&format!(": {x}")), "{text}");
            }
            if !t.title.is_empty() {
                assert!(has(&format!("\"title\": \"{}\"", t.title)), "{text}");
            }
        }
        if !disc.title.is_empty() {
            assert!(has(&format!("\"title\": \"{}\"", disc.title)), "{text}");
        }
        assert_eq!(text.matches("\"number\"").count(), disc.tracks.len());

        // The checker is not a rubber stamp: a corrupt CD-Text pack and a
        // moved lead-out are found.
        let tx = out.join(CDTEXT_NAME);
        let mut b = std::fs::read(&tx).unwrap();
        b[20] ^= 0x40;
        std::fs::write(&tx, b).unwrap();
        let bad = std::process::Command::new("python3")
            .arg("-I")
            .arg(&script)
            .arg(&out)
            .arg("--quiet")
            .output()
            .unwrap();
        assert!(!bad.status.success());
        assert!(String::from_utf8_lossy(&bad.stderr).contains("CRC mismatch"));
    }

    #[test]
    fn writer_refuses_bad_input() {
        let tmp = TempDir::new("bad");
        let disc = sample_disc();
        let pcm_path = tmp.0.join("in.pcm");
        std::fs::write(&pcm_path, vec![0u8; 100]).unwrap();
        assert!(write(&disc, &pcm_path, &tmp.0.join("o")).is_err());
        std::fs::write(&pcm_path, vec![0u8; 1310 * 2352]).unwrap();
        let mut d = disc.clone();
        d.tracks[1].isrc = "BAD".into();
        assert!(write(&d, &pcm_path, &tmp.0.join("o")).is_err());
        let mut d = disc.clone();
        d.upc_ean = "4006381333932".into();
        assert!(write(&d, &pcm_path, &tmp.0.join("o")).is_err());
        // Without CD-Text no CDTEXT.BIN, and a stale one goes away.
        std::fs::create_dir_all(tmp.0.join("o")).unwrap();
        std::fs::write(tmp.0.join("o").join("cdtext.bin"), b"old").unwrap();
        let mut d = disc.clone();
        d.title.clear();
        d.performer.clear();
        d.message.clear();
        d.genre.clear();
        d.upc_ean.clear();
        for t in &mut d.tracks {
            t.title.clear();
            t.performer.clear();
            t.isrc.clear();
        }
        let w = write(&d, &pcm_path, &tmp.0.join("o")).unwrap();
        assert_eq!(w.files.len(), 5);
        assert!(!tmp.0.join("o").join("cdtext.bin").exists());
        let img = read(&tmp.0.join("o")).unwrap();
        assert_eq!(img.disc, d);
    }

    fn pad(s: &str, w: usize) -> String {
        assert!(s.len() <= w);
        format!("{s:<w$}")
    }

    /// Build a 2 track DDP by hand from the published field layout (not with
    /// the writer). Variants: lower case file names on disk, PQ entries with
    /// index 0 and 1, blank hours and control byte 2, a doubled lead-out,
    /// md5sum binary marker lines. With `no_pregap` the image starts at
    /// track 1 index 1.
    fn fixture(dir: &Path, no_pregap: bool) -> Vec<i16> {
        let total = 975u32;
        let image_sectors = if no_pregap { total - 150 } else { total };
        let pcm = noise(image_sectors as usize * 588 * 2, 3);
        std::fs::write(dir.join("image.dat"), le(&pcm)).unwrap();

        let ddpid = [
            pad("DDP 2.00", 8),
            pad("4006381333931", 13),
            pad("", 8),  // MSS
            pad("", 8),  // MSL
            pad("", 1),  // MED
            pad("", 48), // MID
            pad("", 1),  // BK
            pad("CD", 2),
            pad("", 4),  // NSIDE SIDE NLAYER LAYER
            pad("", 2),  // TXT length
            pad("", 33), // TXT
        ]
        .concat();
        assert_eq!(ddpid.len(), 128);
        std::fs::write(dir.join("ddpid"), &ddpid).unwrap();

        let pq_line = |trk: &str, idx: &str, mmssff: &str, cb1: &str, isrc: &str, upc: &str| {
            [
                "VVVS",
                trk,
                idx,
                "  ",
                mmssff,
                cb1,
                "  ",
                &pad(isrc, 12),
                &pad(upc, 13),
                &pad("", 19),
            ]
            .concat()
        };
        let pq = [
            pq_line("00", "00", "000000", "11", "", "4006381333931"),
            pq_line("01", "00", "000000", "11", "", ""),
            pq_line("01", "01", "000200", "11", "USRC17607839", ""),
            pq_line("02", "00", "000600", "21", "GBAYE0601498", ""),
            pq_line("02", "01", "000800", "21", "GBAYE0601498", ""),
            pq_line("AA", "01", "001300", "21", "", "4006381333931"),
            pq_line("AA", "01", "001300", "21", "", "4006381333931"),
        ]
        .concat();
        assert_eq!(pq.len(), 7 * 64);
        std::fs::write(dir.join("pqdescr"), &pq).unwrap();

        let packet =
            |dst: &str, dsl: &str, dss: &str, sub: &str, cdm: &str, pre2: &str, dsi: &str| {
                [
                    "VVVM",
                    dst,
                    &pad("", 8),
                    dsl,
                    &pad(dss, 8),
                    &pad(sub, 8),
                    &pad(cdm, 4),
                    &pad("", 4), // PRE1
                    &pad(pre2, 4),
                    &pad("", 4),  // PST
                    &pad("", 1),  // MED
                    &pad("", 2),  // TRK
                    &pad("", 2),  // IDX
                    &pad("", 12), // ISRC
                    "017",
                    &pad(dsi, 17),
                    &pad("", 37), // NEW, PRE1NT, PAUSE, OFS, padding
                ]
                .concat()
            };
        let ms = [
            packet(
                "D0",
                &format!("{image_sectors:08}"),
                "00000000",
                "",
                "DA70",
                if no_pregap { "0000" } else { "0150" },
                "IMAGE.DAT",
            ),
            packet(
                "S0",
                &format!("{:08}", pq.len()),
                "",
                "PQ DESCR",
                "",
                "",
                "PQDESCR",
            ),
        ]
        .concat();
        assert_eq!(ms.len(), 256);
        std::fs::write(dir.join("ddpms"), &ms).unwrap();

        let mut sums = String::new();
        for (on_disk, listed) in [
            ("ddpid", "DDPID"),
            ("ddpms", "DDPMS"),
            ("pqdescr", "PQDESCR"),
            ("image.dat", "IMAGE.DAT"),
        ] {
            let h = md5::file_hex(&dir.join(on_disk)).unwrap();
            sums.push_str(&format!("{h} *{listed}\r\n"));
        }
        std::fs::write(dir.join("checksum.md5"), sums).unwrap();
        pcm
    }

    #[test]
    fn reads_hand_built_fixture() {
        let tmp = TempDir::new("fx");
        let pcm = fixture(&tmp.0, false);
        let img = read(&tmp.0).unwrap();
        assert!(
            img.checks.iter().all(|c| c.level == Level::Pass),
            "{:#?}",
            img.checks
        );
        let want = Disc {
            upc_ean: "4006381333931".into(),
            tracks: vec![
                CdTrack {
                    isrc: "USRC17607839".into(),
                    pregap_start: 0,
                    start: 150,
                    pre_emphasis: true,
                    ..Default::default()
                },
                CdTrack {
                    isrc: "GBAYE0601498".into(),
                    pregap_start: 450,
                    start: 600,
                    copy_permitted: true,
                    ..Default::default()
                },
            ],
            total_sectors: 975,
            ..Default::default()
        };
        assert_eq!(img.disc, want);
        assert_eq!(img.image_file, tmp.0.join("image.dat"));
        let t2 = read_track_pcm(&img, 1).unwrap();
        assert_eq!(t2, &pcm[600 * 1176..975 * 1176]);
        assert!(cd::red_book_checks(&img.disc)
            .iter()
            .all(|c| c.level != Level::Fail));
    }

    #[test]
    fn reads_image_without_pregap() {
        let tmp = TempDir::new("np");
        let pcm = fixture(&tmp.0, true);
        let img = read(&tmp.0).unwrap();
        assert!(img
            .checks
            .iter()
            .any(|c| c.code == "ddp.image_layout" && c.level == Level::Info));
        assert!(img.checks.iter().all(|c| c.level <= Level::Info));
        assert_eq!(img.segments[0].first_sector, 150);
        let first = read_range_pcm(&img, 0, 151).unwrap();
        assert!(first[..150 * 1176].iter().all(|&s| s == 0));
        assert_eq!(&first[150 * 1176..], &pcm[..1176]);
        assert_eq!(read_track_pcm(&img, 0).unwrap(), &pcm[..300 * 1176]);
    }

    #[test]
    fn missing_checksum_is_a_warning() {
        let tmp = TempDir::new("nc");
        fixture(&tmp.0, false);
        std::fs::remove_file(tmp.0.join("checksum.md5")).unwrap();
        let img = read(&tmp.0).unwrap();
        assert!(img
            .checks
            .iter()
            .any(|c| c.code == "ddp.checksum_missing" && c.level == Level::Warn));
    }

    #[test]
    fn checksum_formats() {
        let h = "d41d8cd98f00b204e9800998ecf8427e";
        let got = parse_checksums(&format!(
            "{h}  IMAGE.DAT\n{h} *DDPID\r\nMD5 (PQDESCR) = {h}\nDDPMS: {h}\n# note\n"
        ));
        let names: Vec<&str> = got.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["IMAGE.DAT", "DDPID", "PQDESCR", "DDPMS"]);
        assert!(got.iter().all(|(_, x)| x == h));
    }
}

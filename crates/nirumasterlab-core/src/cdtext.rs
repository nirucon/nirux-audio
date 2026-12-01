//! CD-Text packs (the lead-in R-W text of an audio CD) as described for MMC
//! READ TOC format 5 and the Red Book CD-Text annex, and as cdrdao, libcdio
//! and libburn implement them.
//!
//! A pack is 18 bytes:
//!
//! | byte  | meaning |
//! |-------|---------|
//! | 0     | pack type (0x80 TITLE ... 0x8F SIZE_INFO) |
//! | 1     | track number of the first character (0 is the disc) |
//! | 2     | sequence counter, 0, 1, 2 ... over the whole block |
//! | 3     | bit 7 double byte flag, bits 4-6 block number, bits 0-3 characters of the current string before this pack (at most 15) |
//! | 4-15  | 12 payload bytes |
//! | 16-17 | CRC-16 CCITT (polynomial 0x1021, initial value 0) of bytes 0-15, inverted, big-endian |
//!
//! Text of one pack type is one stream of NUL-terminated strings, the disc
//! first, then track 1, 2 ..., cut into 12 byte payloads; the last payload
//! is padded with NULs. We write block 0 only, language English (0x09),
//! character code ISO-8859-1 (0x00), never double-byte, and never use the
//! TAB "same as previous" shortcut (the reader understands it).
//!
//! Pack types written: 0x80 TITLE, 0x81 PERFORMER, 0x82 SONGWRITER,
//! 0x83 COMPOSER, 0x84 ARRANGER, 0x85 MESSAGE, 0x87 GENRE (disc only:
//! two byte genre code, big-endian, then the free text), 0x8E UPC/EAN (disc)
//! and ISRC (tracks), then three 0x8F SIZE_INFO packs. A type is left out
//! when the disc and every track have it empty; when any one has it, every
//! track gets a string (possibly empty). The 0x88 TOC packs are left out:
//! they repeat the PQ data, are optional, and one DDP player is known to
//! crash on them (noted in the DDP_master project).
//!
//! The genre code is the matching category when the free text names one of
//! the standard genres ("Rock", "Jazz", "Classical" ...), otherwise 0x0001
//! "not defined"; the text itself is always kept.
//!
//! In a DDP, CDTEXT.BIN is these packs concatenated with no header (what
//! DDP_master, cdda2img and the tools they were checked against use). The
//! decoder also accepts the 4 byte header of a .cdt / READ TOC dump.

use crate::cd::{CdTrack, Disc};

/// Bytes per pack.
pub const PACK_LEN: usize = 18;
/// Packs one block may hold. The sequence counter and the SIZE_INFO
/// "last sequence number" are single bytes; we keep one spare as other
/// mastering tools do.
pub const MAX_PACKS: usize = 255;
/// Language code for English.
pub const LANG_ENGLISH: u8 = 0x09;

pub const TITLE: u8 = 0x80;
pub const PERFORMER: u8 = 0x81;
pub const SONGWRITER: u8 = 0x82;
pub const COMPOSER: u8 = 0x83;
pub const ARRANGER: u8 = 0x84;
pub const MESSAGE: u8 = 0x85;
pub const DISC_ID: u8 = 0x86;
pub const GENRE: u8 = 0x87;
pub const TOC: u8 = 0x88;
pub const TOC2: u8 = 0x89;
pub const UPC_ISRC: u8 = 0x8E;
pub const SIZE_INFO: u8 = 0x8F;

/// The standard genre codes (index = code).
pub const GENRES: [&str; 28] = [
    "Not used",
    "Not defined",
    "Adult Contemporary",
    "Alternative Rock",
    "Childrens Music",
    "Classical",
    "Contemporary Christian",
    "Country",
    "Dance",
    "Easy Listening",
    "Erotic",
    "Folk",
    "Gospel",
    "Hip Hop",
    "Jazz",
    "Latin",
    "Musical",
    "New Age",
    "Opera",
    "Operetta",
    "Pop Music",
    "Rap",
    "Reggae",
    "Rock Music",
    "Rhythm & Blues",
    "Sound Effects",
    "Spoken Word",
    "World Music",
];

/// The genre code for a free text genre: the matching standard category,
/// 1 ("not defined") for anything else, 0 for empty.
pub fn genre_code(genre: &str) -> u16 {
    let g = genre.trim().to_ascii_lowercase();
    if g.is_empty() {
        return 0;
    }
    let alias = match g.as_str() {
        "rock" => "rock music",
        "pop" => "pop music",
        "r&b" | "rnb" | "rhythm and blues" => "rhythm & blues",
        "hip-hop" | "hiphop" => "hip hop",
        "world" => "world music",
        "children" | "childrens" | "children's music" => "childrens music",
        "christian" => "contemporary christian",
        "alternative" => "alternative rock",
        "new-age" => "new age",
        "spoken" => "spoken word",
        "electronic" | "edm" | "house" | "techno" => "dance",
        other => other,
    };
    GENRES
        .iter()
        .enumerate()
        .skip(2)
        .find(|(_, name)| name.to_ascii_lowercase() == alias)
        .map(|(i, _)| i as u16)
        .unwrap_or(1)
}

/// CRC-16 CCITT (polynomial 0x1021, initial value 0, no reflection) of
/// `data`, inverted, as stored in a pack.
pub fn crc(data: &[u8]) -> u16 {
    let mut c: u16 = 0;
    for &b in data {
        c ^= (b as u16) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x1021
            } else {
                c << 1
            };
        }
    }
    !c
}

/// ISO-8859-1 bytes of `s`; anything it cannot carry becomes '?'.
pub fn latin1(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| {
            let u = c as u32;
            if (0x20..=0xFF).contains(&u) && !(0x7F..=0x9F).contains(&u) {
                u as u8
            } else {
                b'?'
            }
        })
        .collect()
}

fn from_latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

fn make_pack(kind: u8, track: u8, seq: u8, pos: u8, payload: &[u8]) -> [u8; 18] {
    let mut p = [0u8; 18];
    p[0] = kind;
    p[1] = track;
    p[2] = seq;
    p[3] = pos.min(15); // block 0, single byte
    p[4..4 + payload.len()].copy_from_slice(payload);
    let c = crc(&p[..16]);
    p[16] = (c >> 8) as u8;
    p[17] = c as u8;
    p
}

/// Cut a stream of (track, bytes) strings into packs of one type.
fn string_packs(kind: u8, items: &[(u8, Vec<u8>)], out: &mut Vec<[u8; 18]>) {
    let mut stream = Vec::new();
    let mut owner = Vec::new(); // (track, position in its string) per byte
    for (track, bytes) in items {
        for (i, &b) in bytes.iter().enumerate() {
            stream.push(b);
            owner.push((*track, i));
        }
        stream.push(0);
        owner.push((*track, bytes.len()));
    }
    for (k, chunk) in stream.chunks(12).enumerate() {
        let (track, pos) = owner[k * 12];
        let seq = out.len() as u8;
        out.push(make_pack(kind, track, seq, pos.min(15) as u8, chunk));
    }
}

/// The CD-Text packs (block 0, English, ISO-8859-1) for a disc. Empty when
/// the disc has no text, ISRC or UPC/EAN at all.
pub fn encode(disc: &Disc) -> Vec<[u8; 18]> {
    type Get = fn(&CdTrack) -> &str;
    let kinds: [(u8, &str, Get); 6] = [
        (TITLE, &disc.title, |t| &t.title),
        (PERFORMER, &disc.performer, |t| &t.performer),
        (SONGWRITER, &disc.songwriter, |t| &t.songwriter),
        (COMPOSER, &disc.composer, |t| &t.composer),
        (ARRANGER, &disc.arranger, |t| &t.arranger),
        (MESSAGE, &disc.message, |t| &t.message),
    ];
    let mut out = Vec::new();
    let track_no = |i: usize| (i + 1).min(99) as u8;
    for (kind, disc_text, get) in kinds {
        if disc_text.is_empty() && disc.tracks.iter().all(|t| get(t).is_empty()) {
            continue;
        }
        let mut items = vec![(0u8, latin1(disc_text))];
        for (i, t) in disc.tracks.iter().enumerate() {
            items.push((track_no(i), latin1(get(t))));
        }
        string_packs(kind, &items, &mut out);
    }
    if !disc.genre.is_empty() {
        let code = genre_code(&disc.genre);
        let mut data = vec![(code >> 8) as u8, code as u8];
        data.extend(latin1(&disc.genre));
        data.push(0);
        for (k, chunk) in data.chunks(12).enumerate() {
            let seq = out.len() as u8;
            out.push(make_pack(GENRE, 0, seq, (k * 12).min(15) as u8, chunk));
        }
    }
    if !disc.upc_ean.is_empty() || disc.tracks.iter().any(|t| !t.isrc.is_empty()) {
        let mut items = vec![(0u8, latin1(&disc.upc_ean))];
        for (i, t) in disc.tracks.iter().enumerate() {
            items.push((track_no(i), latin1(&t.isrc)));
        }
        string_packs(UPC_ISRC, &items, &mut out);
    }
    if out.is_empty() {
        return out;
    }
    let mut counts = [0usize; 16];
    for p in &out {
        counts[(p[0] - 0x80) as usize] += 1;
    }
    counts[15] = 3;
    let total = out.len() + 3;
    let mut info = [0u8; 36];
    info[0] = 0x00; // ISO-8859-1
    info[1] = if disc.tracks.is_empty() { 0 } else { 1 };
    info[2] = disc.tracks.len().min(99) as u8;
    info[3] = 0x00; // no copy protection flags
    for (i, &c) in counts.iter().enumerate() {
        info[4 + i] = c.min(255) as u8;
    }
    info[20] = ((total - 1).min(255)) as u8; // last sequence number of block 0
    info[28] = LANG_ENGLISH; // language of block 0
    for k in 0..3 {
        let seq = out.len() as u8;
        out.push(make_pack(
            SIZE_INFO,
            k as u8,
            seq,
            0,
            &info[k * 12..k * 12 + 12],
        ));
    }
    out
}

/// The packs as one byte stream (the CDTEXT.BIN of a DDP).
pub fn encode_bytes(disc: &Disc) -> Vec<u8> {
    encode(disc).concat()
}

/// Decode CD-Text packs (an optional 4 byte .cdt header is skipped). The
/// returned Disc has the texts, genre, ISRCs and UPC/EAN filled and no
/// positions; the strings list the problems found (bad CRCs, other blocks,
/// odd sequence numbers). An error means the data is not CD-Text at all.
pub fn decode(packs: &[u8]) -> Result<(Disc, Vec<String>), String> {
    let mut problems = Vec::new();
    let data = if packs.len() % PACK_LEN == 4 && packs.len() > 4 {
        problems.push("Skipped a 4 byte header in front of the packs.".to_string());
        &packs[4..]
    } else {
        packs
    };
    if data.is_empty() || data.len() % PACK_LEN != 0 {
        return Err(format!(
            "CD-Text is {} bytes, not a whole number of {PACK_LEN} byte packs.",
            packs.len()
        ));
    }
    let mut good: Vec<&[u8]> = Vec::new();
    let mut crc_zero = 0;
    let mut crc_plain = 0;
    let mut other_blocks = false;
    for (n, p) in data.chunks(PACK_LEN).enumerate() {
        if !(0x80..=0x8F).contains(&p[0]) {
            problems.push(format!("Pack {n} has the unknown type 0x{:02X}.", p[0]));
            continue;
        }
        let stored = u16::from_be_bytes([p[16], p[17]]);
        let want = crc(&p[..16]);
        if stored != want {
            if stored == 0 {
                crc_zero += 1;
            } else if stored == !want {
                crc_plain += 1;
            } else {
                problems.push(format!("Pack {n} fails its CRC; it was skipped."));
                continue;
            }
        }
        if (p[3] >> 4) & 7 != 0 {
            other_blocks = true;
            continue;
        }
        if p[3] & 0x80 != 0 {
            problems.push(format!(
                "Pack {n} is double-byte text, which is not supported; it was skipped."
            ));
            continue;
        }
        good.push(p);
    }
    if crc_zero > 0 {
        problems.push(format!(
            "{crc_zero} packs have no CRC (zero); they were accepted."
        ));
    }
    if crc_plain > 0 {
        problems.push(format!(
            "{crc_plain} packs carry a CRC that is not inverted; they were accepted."
        ));
    }
    if other_blocks {
        problems.push("Only block 0 was read; other language blocks were ignored.".into());
    }
    if good.is_empty() {
        return Err("No usable CD-Text packs in block 0.".into());
    }
    for w in good.windows(2) {
        if w[1][2] != w[0][2].wrapping_add(1) {
            problems.push(format!(
                "Sequence number {} follows {}; packs may be missing.",
                w[1][2], w[0][2]
            ));
            break;
        }
    }

    // Size information.
    let size: Vec<u8> = good
        .iter()
        .filter(|p| p[0] == SIZE_INFO)
        .flat_map(|p| p[4..16].to_vec())
        .collect();
    let mut last_track: Option<usize> = None;
    if size.len() >= 36 {
        if size[0] != 0x00 && size[0] != 0x01 {
            problems.push(format!(
                "Character code 0x{:02X} is not ISO-8859-1 or ASCII; text may be wrong.",
                size[0]
            ));
        }
        if size[1] > 1 {
            problems.push(format!("The first track is {}, not 1.", size[1]));
        }
        last_track = Some(size[2] as usize);
        let mut counts = [0usize; 16];
        for p in &good {
            counts[(p[0] - 0x80) as usize] += 1;
        }
        for (i, &c) in counts.iter().enumerate() {
            if size[4 + i] as usize != c {
                problems.push(format!(
                    "Size info says {} packs of type 0x{:02X}, found {c}.",
                    size[4 + i],
                    0x80 + i
                ));
            }
        }
    } else {
        problems.push("No size information packs (0x8F).".into());
    }

    // Strings per type, by track number.
    let mut strings: Vec<(u8, Vec<(usize, String)>)> = Vec::new();
    let mut genre_bytes = Vec::new();
    for kind in [
        TITLE, PERFORMER, SONGWRITER, COMPOSER, ARRANGER, MESSAGE, UPC_ISRC,
    ] {
        let ps: Vec<&&[u8]> = good.iter().filter(|p| p[0] == kind).collect();
        if ps.is_empty() {
            continue;
        }
        let first = (ps[0][1] & 0x7F) as usize;
        let mut stream = Vec::new();
        for p in &ps {
            stream.extend_from_slice(&p[4..16]);
        }
        // Drop the padding after the last terminator.
        while stream.len() > 1 && stream[stream.len() - 1] == 0 && stream[stream.len() - 2] == 0 {
            stream.pop();
        }
        if stream.last() == Some(&0) {
            stream.pop();
        }
        let mut list = Vec::new();
        let mut prev = String::new();
        for (k, s) in stream.split(|&b| b == 0).enumerate() {
            let mut text = from_latin1(s);
            if text == "\t" {
                text = prev.clone();
            }
            prev = text.clone();
            list.push((first + k, text));
        }
        strings.push((kind, list));
    }
    for p in good.iter().filter(|p| p[0] == GENRE) {
        genre_bytes.extend_from_slice(&p[4..16]);
    }

    let max_track = last_track.unwrap_or_else(|| {
        strings
            .iter()
            .flat_map(|(_, l)| l.iter().filter(|(_, s)| !s.is_empty()).map(|(n, _)| *n))
            .max()
            .unwrap_or(0)
    });
    let mut disc = Disc {
        tracks: vec![CdTrack::default(); max_track.min(99)],
        ..Default::default()
    };
    for (kind, list) in strings {
        for (n, text) in list {
            if n > max_track {
                if !text.is_empty() {
                    problems.push(format!(
                        "Text for track {n} of type 0x{kind:02X} lies beyond the last track."
                    ));
                }
                continue;
            }
            let slot = if n == 0 {
                match kind {
                    TITLE => &mut disc.title,
                    PERFORMER => &mut disc.performer,
                    SONGWRITER => &mut disc.songwriter,
                    COMPOSER => &mut disc.composer,
                    ARRANGER => &mut disc.arranger,
                    MESSAGE => &mut disc.message,
                    _ => &mut disc.upc_ean,
                }
            } else {
                let t = &mut disc.tracks[n - 1];
                match kind {
                    TITLE => &mut t.title,
                    PERFORMER => &mut t.performer,
                    SONGWRITER => &mut t.songwriter,
                    COMPOSER => &mut t.composer,
                    ARRANGER => &mut t.arranger,
                    MESSAGE => &mut t.message,
                    _ => &mut t.isrc,
                }
            };
            *slot = text;
        }
    }
    if genre_bytes.len() >= 2 {
        let code = u16::from_be_bytes([genre_bytes[0], genre_bytes[1]]);
        let text_end = genre_bytes[2..]
            .iter()
            .position(|&b| b == 0)
            .map(|e| e + 2)
            .unwrap_or(genre_bytes.len());
        let text = from_latin1(&genre_bytes[2..text_end]);
        disc.genre = if !text.is_empty() {
            text
        } else if code >= 2 {
            GENRES
                .get(code as usize)
                .map(|s| s.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
    }
    Ok((disc, problems))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Disc {
        let mut d = crate::cd::tests::disc_with(&[60, 70, 80]);
        d.title = "Sm\u{e5} Ljus i M\u{f6}rkret".into();
        d.performer = "The Long Named Performer Ensemble".into();
        d.composer = "Composer".into();
        d.genre = "Jazz".into();
        d.upc_ean = "4006381333931".into();
        for (i, t) in d.tracks.iter_mut().enumerate() {
            t.title = format!("Track number {} with a longer title \u{e9}", i + 1);
            t.isrc = format!("USRC1760783{i}");
        }
        d.tracks[1].performer = "Guest".into();
        d.tracks[2].message = "Thanks".into();
        d
    }

    #[test]
    fn known_crc() {
        // Computed independently with Python: binascii.crc_hqx(pack, 0) ^ 0xFFFF
        // (crc_hqx is CRC-16 CCITT, polynomial 0x1021, the XMODEM form).
        let mut pack = vec![0x80, 0x00, 0x00, 0x00];
        pack.extend_from_slice(b"Hello World!");
        assert_eq!(crc(&pack), 0xFB5D);
        let p = make_pack(0x80, 0, 0, 0, b"Hello World!");
        assert_eq!(&p[16..], &[0xFB, 0x5D]);
        // CRC-16/XMODEM check value for "123456789" is 0x31C3; stored inverted.
        assert_eq!(crc(b"123456789"), !0x31C3);
    }

    #[test]
    fn round_trip() {
        let d = sample();
        let packs = encode(&d);
        for p in &packs {
            assert_eq!(u16::from_be_bytes([p[16], p[17]]), crc(&p[..16]));
        }
        // Sequence numbers run 0, 1, 2 ...
        for (i, p) in packs.iter().enumerate() {
            assert_eq!(p[2] as usize, i);
        }
        let (back, problems) = decode(&encode_bytes(&d)).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.title, d.title);
        assert_eq!(back.performer, d.performer);
        assert_eq!(back.composer, d.composer);
        assert_eq!(back.genre, "Jazz");
        assert_eq!(back.upc_ean, d.upc_ean);
        assert_eq!(back.tracks.len(), 3);
        for (a, b) in back.tracks.iter().zip(&d.tracks) {
            assert_eq!(a.title, b.title);
            assert_eq!(a.performer, b.performer);
            assert_eq!(a.message, b.message);
            assert_eq!(a.isrc, b.isrc);
            assert_eq!(a.songwriter, "");
        }
        // No songwriter or arranger packs; size info counts are right.
        assert!(packs.iter().all(|p| p[0] != SONGWRITER && p[0] != ARRANGER));
        let last3: Vec<u8> = packs[packs.len() - 3..]
            .iter()
            .flat_map(|p| p[4..16].to_vec())
            .collect();
        assert_eq!(last3[0], 0); // ISO-8859-1
        assert_eq!((last3[1], last3[2]), (1, 3));
        assert_eq!(last3[4 + 15], 3);
        assert_eq!(last3[20] as usize, packs.len() - 1);
        assert_eq!(last3[28], LANG_ENGLISH);
    }

    #[test]
    fn character_position_and_track_fields() {
        let mut d = crate::cd::tests::disc_with(&[60, 60]);
        d.title = "ABCDEFGHIJKLMNOPQRST".into(); // 20 chars
        d.tracks[0].title = "x".into();
        let packs = encode(&d);
        // Pack 0: disc, position 0. Pack 1: still the disc title, 12 chars in.
        assert_eq!((packs[0][1], packs[0][3]), (0, 0));
        assert_eq!((packs[1][1], packs[1][3]), (0, 12));
        // Payload of pack 1: "MNOPQRST\0x\0\0"
        assert_eq!(&packs[1][4..16], b"MNOPQRST\0x\0\0");
        // Track 2 title is empty but present.
        let (back, _) = decode(&encode_bytes(&d)).unwrap();
        assert_eq!(back.tracks[0].title, "x");
        assert_eq!(back.tracks[1].title, "");
    }

    #[test]
    fn crc_errors_and_header() {
        let d = sample();
        let mut bytes = encode_bytes(&d);
        bytes[5] ^= 0x20;
        let (_, problems) = decode(&bytes).unwrap();
        assert!(problems.iter().any(|p| p.contains("fails its CRC")));
        let mut with_header = vec![0, 0, 0, 0];
        with_header.extend(encode_bytes(&d));
        let (back, problems) = decode(&with_header).unwrap();
        assert_eq!(back.title, d.title);
        assert!(problems.iter().any(|p| p.contains("header")));
        assert!(decode(&[0u8; 17]).is_err());
    }

    #[test]
    fn tab_repeats_previous() {
        let mut stream = b"Disc\0Song\0\t\0".to_vec();
        stream.resize(12, 0);
        let p = make_pack(TITLE, 0, 0, 0, &stream);
        let (d, _) = decode(&p).unwrap();
        assert_eq!(d.tracks.len(), 2);
        assert_eq!(d.tracks[1].title, "Song");
    }

    #[test]
    fn genre_codes() {
        assert_eq!(genre_code(""), 0);
        assert_eq!(genre_code("Rock"), 23);
        assert_eq!(genre_code("classical"), 5);
        assert_eq!(genre_code("Doom Jazz"), 1);
        assert!(encode(&Disc::default()).is_empty());
    }
}

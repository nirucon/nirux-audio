//! Vorbis comments for Ogg Opus files: the OpusTags packet rewritten in
//! a file ffmpeg encoded, and read back.
//!
//! Why: ffmpeg (6.x) cannot put a cover into an Ogg file (its Ogg muxer
//! refuses a picture stream), and a `METADATA_BLOCK_PICTURE` comment
//! given with `-metadata` would put a base64 picture on the command line
//! (Linux limits one argument to 128 KiB). `opusenc --picture` could do
//! it, but it is a second tool to install, and its tags would differ from
//! the other formats. So ffmpeg encodes without tags and [`retag`]
//! replaces the comment header with ours, for every file the same way.
//!
//! The Ogg rules followed (RFC 3533, RFC 7845):
//!
//! * The first page holds only the identification header (OpusHead), the
//!   comment header (OpusTags) starts on the second page and ends a page,
//!   and audio starts on a new page. [`retag`] refuses a file that does
//!   not look like that instead of guessing.
//! * The new comment header is laced into pages of at most 255 segments
//!   (a packet longer than that continues on the next page with the
//!   "continued" flag; a page on which no packet ends has granule -1, the
//!   last one granule 0, as for every header page).
//! * Every later page keeps its contents and granule; its sequence
//!   number moves by the change in the number of header pages, and every
//!   written page gets a new CRC (polynomial 0x04C11DB7, initial value 0,
//!   no reflection, computed with the CRC field set to zero).
//! * The vendor string of ffmpeg's comment header (its libavformat
//!   version) is kept.
//!
//! The picture is the FLAC PICTURE block (type 3, front cover) in base64,
//! under `METADATA_BLOCK_PICTURE`, as the Vorbis comment field
//! recommendations and RFC 7845 describe it.

const fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut r = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            r = if r & 0x8000_0000 != 0 {
                (r << 1) ^ 0x04c1_1db7
            } else {
                r << 1
            };
            k += 1;
        }
        t[i] = r;
        i += 1;
    }
    t
}

static CRC: [u32; 256] = crc_table();

fn crc(data: &[u8]) -> u32 {
    let mut c = 0u32;
    for &b in data {
        c = (c << 8) ^ CRC[((c >> 24) as u8 ^ b) as usize];
    }
    c
}

/// One Ogg page.
#[derive(Clone, Debug)]
struct Page {
    flags: u8,
    granule: u64,
    serial: u32,
    seq: u32,
    lacing: Vec<u8>,
    body: Vec<u8>,
}

impl Page {
    fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(27 + self.lacing.len() + self.body.len());
        b.extend_from_slice(b"OggS");
        b.push(0);
        b.push(self.flags);
        b.extend_from_slice(&self.granule.to_le_bytes());
        b.extend_from_slice(&self.serial.to_le_bytes());
        b.extend_from_slice(&self.seq.to_le_bytes());
        b.extend_from_slice(&[0, 0, 0, 0]);
        b.push(self.lacing.len() as u8);
        b.extend_from_slice(&self.lacing);
        b.extend_from_slice(&self.body);
        let c = crc(&b);
        b[22..26].copy_from_slice(&c.to_le_bytes());
        b
    }

    /// Whether a packet ends on this page.
    fn ends_packet(&self) -> bool {
        self.lacing.iter().any(|&l| l < 255)
    }
}

fn pages(data: &[u8]) -> Result<Vec<Page>, String> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < data.len() {
        if at + 27 > data.len() || &data[at..at + 4] != b"OggS" || data[at + 4] != 0 {
            return Err("not an Ogg stream".into());
        }
        let n = data[at + 26] as usize;
        let lacing = data
            .get(at + 27..at + 27 + n)
            .ok_or("a truncated Ogg page")?
            .to_vec();
        let len: usize = lacing.iter().map(|&l| l as usize).sum();
        let start = at + 27 + n;
        let body = data
            .get(start..start + len)
            .ok_or("a truncated Ogg page")?
            .to_vec();
        let mut whole = data[at..start + len].to_vec();
        let stored = u32::from_le_bytes([whole[22], whole[23], whole[24], whole[25]]);
        whole[22..26].copy_from_slice(&[0, 0, 0, 0]);
        if crc(&whole) != stored {
            return Err("an Ogg page with a bad checksum".into());
        }
        let g = &data[at + 6..at + 14];
        out.push(Page {
            flags: data[at + 5],
            granule: u64::from_le_bytes([g[0], g[1], g[2], g[3], g[4], g[5], g[6], g[7]]),
            serial: u32::from_le_bytes([
                data[at + 14],
                data[at + 15],
                data[at + 16],
                data[at + 17],
            ]),
            seq: u32::from_le_bytes([data[at + 18], data[at + 19], data[at + 20], data[at + 21]]),
            lacing,
            body,
        });
        at = start + len;
    }
    Ok(out)
}

/// Lace `packet` into header pages starting at sequence number `seq`.
fn lace(packet: &[u8], serial: u32, seq: u32) -> Vec<Page> {
    let mut segs: Vec<u8> = Vec::with_capacity(packet.len() / 255 + 1);
    let mut left = packet.len();
    while left >= 255 {
        segs.push(255);
        left -= 255;
    }
    segs.push(left as u8);
    let mut out = Vec::new();
    let mut at = 0usize;
    for (k, chunk) in segs.chunks(255).enumerate() {
        let len: usize = chunk.iter().map(|&l| l as usize).sum();
        let last = (k + 1) * 255 >= segs.len();
        out.push(Page {
            flags: if k > 0 { 1 } else { 0 },
            granule: if last { 0 } else { u64::MAX },
            serial,
            seq: seq + k as u32,
            lacing: chunk.to_vec(),
            body: packet[at..at + len].to_vec(),
        });
        at += len;
    }
    out
}

/// The comment header for `comments` (`KEY=value` pairs) and `vendor`.
pub fn opus_tags(vendor: &str, comments: &[(String, String)]) -> Vec<u8> {
    let mut b = b"OpusTags".to_vec();
    b.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    b.extend_from_slice(vendor.as_bytes());
    b.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for (k, v) in comments {
        let e = format!("{k}={v}");
        b.extend_from_slice(&(e.len() as u32).to_le_bytes());
        b.extend_from_slice(e.as_bytes());
    }
    b
}

fn parse_tags(p: &[u8]) -> Result<(String, Vec<(String, String)>), String> {
    if !p.starts_with(b"OpusTags") {
        return Err("no OpusTags header".into());
    }
    let mut at = 8;
    let next = |at: &mut usize| -> Result<Vec<u8>, String> {
        let n = p
            .get(*at..*at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or("a truncated OpusTags header")?;
        let s = p
            .get(*at + 4..*at + 4 + n)
            .ok_or("a truncated OpusTags header")?
            .to_vec();
        *at += 4 + n;
        Ok(s)
    };
    let vendor = String::from_utf8_lossy(&next(&mut at)?).into_owned();
    let count = p
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .ok_or("a truncated OpusTags header")?;
    at += 4;
    let mut out = Vec::new();
    for _ in 0..count {
        let e = String::from_utf8(next(&mut at)?).map_err(|_| "a comment that is not UTF-8")?;
        let (k, v) = e.split_once('=').ok_or("a comment without '='")?;
        out.push((k.to_string(), v.to_string()));
    }
    Ok((vendor, out))
}

/// The header pages: (OpusHead page, the OpusTags pages, the packet).
fn header(pages: &[Page]) -> Result<(usize, Vec<u8>), String> {
    let first = pages.first().ok_or("an empty Ogg stream")?;
    if first.flags & 2 == 0 || !first.body.starts_with(b"OpusHead") || first.lacing.len() != 1 {
        return Err("not an Ogg Opus stream with the usual first page".into());
    }
    let serial = first.serial;
    let mut packet = Vec::new();
    let mut k = 1;
    loop {
        let p = pages.get(k).ok_or("the Opus comment header is cut short")?;
        if p.serial != serial {
            return Err("an Ogg file with interleaved streams".into());
        }
        packet.extend_from_slice(&p.body);
        k += 1;
        if p.ends_packet() {
            // The comment header must end its page (RFC 7845).
            let ends = p.lacing.iter().position(|&l| l < 255).unwrap_or(0);
            if ends + 1 != p.lacing.len() {
                return Err("audio shares a page with the Opus comment header".into());
            }
            break;
        }
    }
    Ok((k, packet))
}

/// Replace the comment header of an Ogg Opus file (see the module notes).
pub fn retag(data: &[u8], comments: &[(String, String)]) -> Result<Vec<u8>, String> {
    let ps = pages(data)?;
    let (k, old) = header(&ps)?;
    let (vendor, _) = parse_tags(&old)?;
    let serial = ps[0].serial;
    let new = lace(&opus_tags(&vendor, comments), serial, 1);
    let shift = new.len() as i64 - (k as i64 - 1);
    let mut out =
        Vec::with_capacity(data.len() + new.iter().map(|p| p.body.len() + 300).sum::<usize>());
    out.extend_from_slice(&ps[0].bytes());
    for p in &new {
        out.extend_from_slice(&p.bytes());
    }
    for p in &ps[k..] {
        let mut q = p.clone();
        if q.serial == serial {
            q.seq = (q.seq as i64 + shift) as u32;
        }
        out.extend_from_slice(&q.bytes());
    }
    Ok(out)
}

/// The vendor and the comments of an Ogg Opus file.
pub fn read(data: &[u8]) -> Result<(String, Vec<(String, String)>), String> {
    let ps = pages(data)?;
    let (_, packet) = header(&ps)?;
    parse_tags(&packet)
}

// ------------------------------------------------------------------ base64

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (c.get(1).copied().unwrap_or(0) as u32) << 8
            | c.get(2).copied().unwrap_or(0) as u32;
        s.push(B64[(n >> 18) as usize & 63] as char);
        s.push(B64[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        s.push(if c.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    s
}

/// Decode standard base64 (padding optional); None on a bad character.
pub fn unbase64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut acc = 0u32;
    let mut n = 0;
    for c in s.bytes().filter(|&c| c != b'=') {
        let v = B64.iter().position(|&x| x == c)? as u32;
        acc = acc << 6 | v;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(tags_len: usize) -> Vec<u8> {
        let head = Page {
            flags: 2,
            granule: 0,
            serial: 77,
            seq: 0,
            lacing: vec![19],
            body: b"OpusHead\x01\x02\x38\x01\x80\xbb\0\0\0\0\0"[..19].to_vec(),
        };
        let tags = opus_tags("libopus 1.4", &[("X".into(), "y".repeat(tags_len))]);
        let mut out = head.bytes();
        let hp = lace(&tags, 77, 1);
        let n = hp.len() as u32;
        for p in hp {
            out.extend_from_slice(&p.bytes());
        }
        for k in 0..3u32 {
            let p = Page {
                flags: if k == 2 { 4 } else { 0 },
                granule: 960 * (k as u64 + 1),
                serial: 77,
                seq: n + 1 + k,
                lacing: vec![3, 3],
                body: vec![k as u8; 6],
            };
            out.extend_from_slice(&p.bytes());
        }
        out
    }

    #[test]
    fn crc_matches_the_ogg_reference() {
        // The CRC of "123456789" for this polynomial (CRC-32/MPEG-2 without
        // the initial 0xFFFFFFFF and final XOR: CRC-32/BZIP2's sibling).
        assert_eq!(crc(b"123456789"), 0x89a1_897f);
    }

    #[test]
    fn retag_rewrites_pages_and_reads_back() {
        for (before, after) in [(10usize, 70_000usize), (100_000, 5), (10, 10)] {
            let f = stream(before);
            let comments = vec![
                ("TITLE".to_string(), "Svart katedral".to_string()),
                ("ARTIST".to_string(), "Åsa Ödlund".to_string()),
                ("LONG".to_string(), "z".repeat(after)),
            ];
            let out = retag(&f, &comments).unwrap();
            let (vendor, got) = read(&out).unwrap();
            assert_eq!(vendor, "libopus 1.4");
            assert_eq!(got, comments);
            // Pages are numbered without holes and the audio pages keep
            // their contents and granules.
            let ps = pages(&out).unwrap();
            for (i, p) in ps.iter().enumerate() {
                assert_eq!(p.seq, i as u32);
            }
            let audio: Vec<&Page> = ps
                .iter()
                .filter(|p| p.granule != 0 && p.granule != u64::MAX)
                .collect();
            assert_eq!(audio.len(), 3);
            assert_eq!(audio[2].body, vec![2u8; 6]);
            assert_eq!(audio[2].flags, 4);
            if after > 70_000 - 1 {
                assert!(ps.len() > 5);
                assert_eq!(ps[2].flags & 1, 1);
            }
        }
    }

    #[test]
    fn bad_streams_are_refused() {
        assert!(retag(b"", &[]).is_err());
        let mut f = stream(5);
        let at = f.len() - 3;
        f[at] ^= 1;
        assert!(retag(&f, &[]).unwrap_err().contains("checksum"));
        assert!(read(b"OggS").is_err());
    }

    #[test]
    fn base64_round_trips() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        let data: Vec<u8> = (0..=255u8).collect();
        assert_eq!(unbase64(&base64(&data)).unwrap(), data);
        assert!(unbase64("**").is_none());
    }
}
